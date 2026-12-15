use std::collections::BTreeSet;

use super::{GitFixture, owner_for};
use crate::tests::{
    embedded_migrator, migrate, migration_connection, required_test_url, test_idempotency,
};
use linex_application::{
    AddMembershipCommand, TenancyFailure,
    connections::{
        ConnectionAuthority, ConnectionOperationState, CredentialBinding, CredentialType,
        EncryptedCredential, EncryptionFailure, limiter::Admission,
    },
    git_connections::{
        discovery::{
            DiscoveryCandidate, GitDiscoveryOutcome, GitDiscoveryRepository, StartGitDiscovery,
        },
        state::GitProtocolHashes,
    },
    key_lifecycle::{CredentialRekey, KeyLifecycleAuthority, RotationReason},
};
use linex_domain::{
    ConnectionOperationId, CredentialVersionId, GitHubUserId, MembershipId, NormalizedEmail,
    OrganizationRole,
};

const OLD: &str = "github-fixture-v1";
const NEW: &str = "github-fixture-v2";

fn command(key: u8) -> StartGitDiscovery {
    StartGitDiscovery {
        id: ConnectionOperationId::generate(),
        app_id: 7,
        material_version: CredentialVersionId::generate(),
        envelope: EncryptedCredential {
            algorithm: "AES-256-GCM".to_owned(),
            key_version: OLD.to_owned(),
            nonce: vec![key; 12],
            ciphertext: vec![0xA7; 146],
        },
        hashes: hashes(),
        idempotency: test_idempotency(key),
    }
}

fn hashes() -> GitProtocolHashes {
    GitProtocolHashes {
        state: [1; 32],
        browser_binding: [2; 32],
    }
}

#[tokio::test]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
#[allow(
    clippy::too_many_lines,
    reason = "the same two replicas exercise the complete browser proof lifecycle"
)]
async fn postgres_m3_3_1_contract() {
    let f = GitFixture::new().await;
    let authority = f.authority.clone();
    let organization = authority.organization_id().unwrap();
    let owner = owner_for(f.first.as_ref(), authority.actor(), organization).await;
    f.first
        .add_membership_as_owner(
            owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("github-other@example.invalid").unwrap(),
                role: OrganizationRole::Owner,
                idempotency: test_idempotency(221),
            },
        )
        .await
        .unwrap();
    let same_org = ConnectionAuthority::Owner(
        owner_for(f.second.as_ref(), f.other.actor(), organization).await,
    );

    let created = f
        .first
        .start(authority.clone(), command(222))
        .await
        .unwrap();
    assert_eq!(
        f.second
            .start(authority.clone(), command(222))
            .await
            .unwrap()
            .id,
        created.id
    );
    for denied in [same_org, f.other.clone()] {
        assert!(matches!(
            GitDiscoveryRepository::read(f.second.as_ref(), denied.clone(), created.id).await,
            Err(TenancyFailure::NotFound)
        ));
        let mut tx = crate::connections::begin(f.second.as_ref(), &denied)
            .await
            .unwrap();
        let found: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM linex.github_installation_discoveries WHERE id=$1)",
        )
        .bind(created.id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert!(!found);
    }
    let mut tx = crate::connections::begin(f.second.as_ref(), &authority)
        .await
        .unwrap();
    let removed = sqlx::query("DELETE FROM linex.github_installation_discoveries WHERE id=$1")
        .bind(created.id.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(removed.rows_affected(), 0);
    tx.commit().await.unwrap();

    let forbidden = GitProtocolHashes {
        state: [51; 32],
        ..hashes()
    };
    assert!(matches!(
        f.first
            .claim(authority.clone(), created.id, forbidden)
            .await,
        Err(TenancyFailure::Forbidden)
    ));
    let (a, b) = tokio::join!(
        f.first.claim(authority.clone(), created.id, hashes()),
        f.second.claim(authority.clone(), created.id, hashes())
    );
    let ((Ok(claim), Err(TenancyFailure::Forbidden)) | (Err(TenancyFailure::Forbidden), Ok(claim))) =
        (a, b)
    else {
        panic!("one replica must claim the browser proof");
    };
    assert_eq!(
        claim.binding.credential_type,
        CredentialType::GitAppDiscoveryMaterial
    );
    assert!(matches!(
        f.first
            .admit(authority.clone(), claim.lease, f.service.policy)
            .await
            .unwrap(),
        Admission::Reserved(_)
    ));
    let stale = linex_application::git_connections::discovery::GitDiscoveryLease {
        fence: claim.lease.fence + 1,
        ..claim.lease
    };
    assert!(f.second.recheck(authority.clone(), stale).await.is_err());
    let options = vec![DiscoveryCandidate {
        installation_id: 9_007_199_254_740_993,
        account_name: "fixture-account".to_owned(),
    }];
    f.second
        .finish(
            authority.clone(),
            claim.lease,
            GitDiscoveryOutcome::Verified(options.clone()),
        )
        .await
        .unwrap();
    let catalog = GitDiscoveryRepository::read(f.first.as_ref(), authority.clone(), created.id)
        .await
        .unwrap();
    assert_eq!(catalog.state, ConnectionOperationState::Succeeded);
    assert_eq!(catalog.candidates, options);

    let mut migration = migration_connection(&f.migration_url).await;
    sqlx::query("ALTER TABLE linex.github_installation_discoveries NO FORCE ROW LEVEL SECURITY")
        .execute(&mut migration)
        .await
        .unwrap();
    sqlx::query("UPDATE linex.github_installation_discoveries SET created_at=clock_timestamp()-interval '2 minutes', expires_at=clock_timestamp()-interval '1 minute' WHERE id=$1")
        .bind(created.id.as_uuid()).execute(&mut migration).await.unwrap();
    sqlx::query("ALTER TABLE linex.github_installation_discoveries FORCE ROW LEVEL SECURITY")
        .execute(&mut migration)
        .await
        .unwrap();
    assert!(
        GitDiscoveryRepository::read(f.first.as_ref(), authority.clone(), created.id)
            .await
            .unwrap()
            .candidates
            .is_empty()
    );
    let replaced = f.second.start(authority, command(222)).await.unwrap();
    assert_ne!(replaced.id, created.id);
    rotate_pending_material(&f, replaced.id).await;
}

struct RekeyDiscovery;

impl CredentialRekey for RekeyDiscovery {
    fn supports(&self, version: &str) -> bool {
        [OLD, NEW].contains(&version)
    }

    fn rekey(
        &self,
        binding: CredentialBinding,
        source: &EncryptedCredential,
        destination: &str,
    ) -> Result<EncryptedCredential, EncryptionFailure> {
        assert_eq!(
            binding.credential_type,
            CredentialType::GitAppDiscoveryMaterial
        );
        assert_eq!(source.key_version, OLD);
        assert_eq!(destination, NEW);
        Ok(EncryptedCredential {
            algorithm: source.algorithm.clone(),
            key_version: destination.to_owned(),
            nonce: vec![0x54; 12],
            ciphertext: vec![0x69; 146],
        })
    }
}

async fn rotate_pending_material(f: &GitFixture, attempt: ConnectionOperationId) {
    let admin = KeyLifecycleAuthority::reauthorize(
        f.administrator.administrator_id(),
        GitHubUserId::new(40_001).unwrap(),
        f.administrator.correlation_id(),
        &BTreeSet::from([40_001]),
    )
    .unwrap();
    let rotation = f
        .first
        .start_key_rotation(
            admin,
            OLD,
            NEW,
            RotationReason::ScheduledRotation,
            &RekeyDiscovery,
        )
        .await
        .unwrap();
    // Two organization checkpoints, one nonempty batch, and final verification.
    for _ in 0..4 {
        assert!(
            f.second
                .advance_key_rotation(admin, rotation, &RekeyDiscovery)
                .await
                .unwrap()
        );
    }
    let verified = f
        .first
        .key_rotation_status(admin, Some(rotation))
        .await
        .unwrap();
    assert_eq!(verified.state, "verified");
    assert_eq!(verified.envelopes_rotated, 1);
    let claimed = f
        .first
        .claim(f.authority.clone(), attempt, hashes())
        .await
        .unwrap();
    assert_eq!(claimed.envelope.key_version, NEW);
    assert_eq!(claimed.envelope.ciphertext, [0x69; 146]);
}

#[tokio::test]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn postgres_m3_3_1_upgrade_contract() {
    use linex_application::git_connections::state::GitConnectionRepository;
    let f = GitFixture::through(Some(26)).await;
    let before = f.connect(225).await;
    let mut migration = migration_connection(&f.migration_url).await;
    let absent: bool =
        sqlx::query_scalar("SELECT to_regclass('linex.github_installation_discoveries') IS NULL")
            .fetch_one(&mut migration)
            .await
            .unwrap();
    assert!(absent);
    let runtime = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    migrate(&runtime, &f.migration_url).await;
    assert!(
        embedded_migrator()
            .iter()
            .any(|migration| migration.version == 27)
    );
    let existing = GitConnectionRepository::read(f.second.as_ref(), f.authority.clone(), before.id)
        .await
        .unwrap();
    assert_eq!(existing.installation_id, before.installation_id);
    assert_eq!(
        f.second
            .start(f.authority, command(226))
            .await
            .unwrap()
            .state,
        ConnectionOperationState::Pending
    );
}
