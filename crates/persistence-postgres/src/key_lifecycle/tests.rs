//! Disposable schema-23 fixture to exercise the production key lifecycle.

use super::*;
use linex_application::{
    connections::{
        ConnectionRepository, CredentialBinding, EncryptedCredential, EncryptionFailure,
    },
    key_lifecycle::{
        BackupEvidence, BackupEvidenceKind, CredentialRekey, KeyLifecycleAuthority,
        KeyLifecycleFailure, RotationReason,
    },
};
use linex_domain::{CredentialVersionId, ProviderConnectionId};

const OLD: &str = "legacy-test-key";
const NEW: &str = "new-test-key";
const REASON: RotationReason = RotationReason::ScheduledRotation;

struct Rekey {
    authentic: bool,
}
impl CredentialRekey for Rekey {
    fn supports(&self, version: &str) -> bool {
        [OLD, NEW].contains(&version)
    }

    fn rekey(
        &self,
        _binding: CredentialBinding,
        source: &EncryptedCredential,
        destination: &str,
    ) -> Result<EncryptedCredential, EncryptionFailure> {
        if !self.authentic {
            return Err(EncryptionFailure);
        }
        Ok(EncryptedCredential {
            algorithm: source.algorithm.clone(),
            key_version: destination.to_owned(),
            nonce: vec![0x87; 12],
            ciphertext: vec![0x27; 32],
        })
    }
}

fn pool(url: &str) -> PostgresPersistence {
    PostgresPersistence::connect_lazy(runtime_options(url), RuntimePoolConfig::new(4).unwrap())
        .unwrap()
}

async fn provision_legacy(
    repository: &PostgresPersistence,
    migration_url: &str,
) -> (
    KeyLifecycleAuthority,
    OrganizationOwnerContext,
    CredentialVersionId,
) {
    let admin = repository
        .resolve_and_refresh(provider_identity(
            51_001,
            "key-rotation-admin",
            Some(("key-rotation-admin@example.invalid", true)),
        ))
        .await
        .unwrap();
    let identity = repository
        .resolve_and_refresh(provider_identity(
            51_002,
            "key-rotation-owner",
            Some(("key-rotation-owner@example.invalid", true)),
        ))
        .await
        .unwrap();
    let admin_user = AuthenticatedUserContext::from_authenticated_session(
        admin.user_id,
        CorrelationId::generate(),
    );
    let authority =
        KeyLifecycleAuthority::authorize(admin_user, &admin, &BTreeSet::from([51_001])).unwrap();
    let org = OrganizationId::generate();
    repository
        .create_organization(
            authority.scope(PlatformScope::Global),
            CreateOrganizationCommand {
                organization_id: org,
                display_name: OrganizationName::new("Rotation upgrade fixture").unwrap(),
                first_membership_id: MembershipId::generate(),
                first_owner_email: NormalizedEmail::new("key-rotation-owner@example.invalid")
                    .unwrap(),
                idempotency: test_idempotency(99),
            },
        )
        .await
        .unwrap();
    let identity = AuthenticatedUserContext::from_authenticated_session(
        identity.user_id,
        CorrelationId::generate(),
    );
    let membership = repository
        .membership_authorization(identity, org)
        .await
        .unwrap();
    let owner = authorize_organization_owner(
        authorize_organization_member(identity, org, membership).unwrap(),
    )
    .unwrap();
    let mut migration = migration_connection(migration_url).await;
    let mut tx = migration.begin().await.unwrap();
    tx.execute(
        "ALTER TABLE linex.plane_connections NO FORCE ROW LEVEL SECURITY;
                ALTER TABLE linex.plane_credential_versions NO FORCE ROW LEVEL SECURITY;",
    )
    .await
    .unwrap();
    let conn = ProviderConnectionId::generate();
    let version = CredentialVersionId::generate();
    sqlx::query("INSERT INTO linex.credential_key_references (key_version) VALUES ($1)")
        .bind(OLD)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO linex.plane_connections (id,organization_id,display_name,workspace_slug,revision,
        current_version_id,check_sequence,created_at,removed_at) VALUES ($1,$2,'Legacy removed connection',
        'legacy',2,$3,0,transaction_timestamp(),transaction_timestamp())")
        .bind(conn.as_uuid()).bind(org.as_uuid()).bind(version.as_uuid()).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.plane_credential_versions (id,organization_id,connection_id,credential_type,
        algorithm,key_version,nonce,ciphertext,created_at)
        VALUES ($1,$2,$3,'ticket_api_key','AES-256-GCM',$4,$5,$6,transaction_timestamp())")
        .bind(version.as_uuid()).bind(org.as_uuid()).bind(conn.as_uuid()).bind(OLD)
        .bind(vec![0x13_u8;12]).bind(vec![0xA4_u8;32]).execute(&mut *tx).await.unwrap();
    tx.execute(
        "SET CONSTRAINTS ALL IMMEDIATE;
        ALTER TABLE linex.plane_connections FORCE ROW LEVEL SECURITY;
        ALTER TABLE linex.plane_credential_versions FORCE ROW LEVEL SECURITY;",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    (authority, owner, version)
}

async fn check_tenant_scope(
    repository: &PostgresPersistence,
    admin: KeyLifecycleAuthority,
    owner: OrganizationOwnerContext,
) {
    let mut tx =
        crate::context::begin_platform(repository.test_pool(), admin.scope(PlatformScope::Global))
            .await
            .unwrap();
    for (org, expected) in [
        (OrganizationId::generate(), 0),
        (owner.organization_id(), 1),
    ] {
        crate::context::enter_key_lifecycle(&mut tx, admin.scope(PlatformScope::Organization(org)))
            .await
            .unwrap();
        let visible: i64 =
            sqlx::query_scalar("SELECT count(*) FROM linex.plane_credential_versions")
                .fetch_one(&mut *tx)
                .await
                .unwrap();
        assert_eq!(visible, expected);
    }
    tx.rollback().await.unwrap();
}

async fn check_bounded_inventory_plans(
    repository: &PostgresPersistence,
    admin: KeyLifecycleAuthority,
    organization: OrganizationId,
) {
    let mut tx = crate::context::begin_platform(
        repository.test_pool(),
        admin.scope(PlatformScope::Organization(organization)),
    )
    .await
    .unwrap();
    crate::context::enter_key_lifecycle(
        &mut tx,
        admin.scope(PlatformScope::Organization(organization)),
    )
    .await
    .unwrap();
    // Even with tiny fixture tables, certify each key/tenant ordered path.
    tx.execute("SET LOCAL enable_seqscan = off").await.unwrap();
    let plans = [
        ("plane_credential_versions_rotation", sqlx::query_scalar(
            "EXPLAIN (COSTS OFF) SELECT id,connection_id,id,algorithm,nonce,ciphertext
            FROM linex.plane_credential_versions WHERE key_version=$1 AND organization_id=$2 ORDER BY id LIMIT 16")),
        ("project_webhook_versions_rotation", sqlx::query_scalar(
            "EXPLAIN (COSTS OFF) SELECT id,project_id,id,algorithm,nonce,ciphertext
            FROM linex.project_webhook_versions WHERE key_version=$1 AND organization_id=$2 ORDER BY id LIMIT 16")),
        ("github_connection_operations_rotation", sqlx::query_scalar(
            "EXPLAIN (COSTS OFF) SELECT id,connection_id,material_id,algorithm,nonce,ciphertext
            FROM linex.github_connection_operations WHERE key_version=$1 AND organization_id=$2 ORDER BY id LIMIT 16")),
        ("codex_credential_versions_rotation", sqlx::query_scalar(
            "EXPLAIN (COSTS OFF) SELECT id,organization_id,id,algorithm,nonce,ciphertext,kind
            FROM linex.codex_credential_versions WHERE key_version=$1 AND organization_id=$2 ORDER BY id LIMIT 16")),
        ("codex_device_attempts_rotation", sqlx::query_scalar(
            "EXPLAIN (COSTS OFF) SELECT id,organization_id,id,algorithm,nonce,ciphertext
            FROM linex.codex_device_attempts WHERE key_version=$1 AND organization_id=$2 ORDER BY id LIMIT 16")),
    ];
    for (index, query) in plans {
        let plan: Vec<String> = query
            .bind(OLD)
            .bind(organization.as_uuid())
            .fetch_all(&mut *tx)
            .await
            .unwrap();
        assert!(
            plan.iter().any(|line| line.contains(index)),
            "missing bounded inventory index"
        );
    }
    tx.rollback().await.unwrap();
}

async fn reject_after_allowlist_revocation(
    repository: &PostgresPersistence,
    administrator: KeyLifecycleAuthority,
    id: linex_domain::CredentialKeyRotationId,
) -> linex_domain::CredentialKeyRotationId {
    let pending = repository.next_key_rotation().await.unwrap().unwrap();
    assert_eq!(pending.id, id);
    let revoked = KeyLifecycleAuthority::reauthorize(
        pending.actor,
        GitHubUserId::new(pending.github_user_id).unwrap(),
        pending.correlation,
        &BTreeSet::new(),
    );
    assert_eq!(revoked.unwrap_err(), KeyLifecycleFailure::Forbidden);
    repository.reject_key_rotation(pending).await.unwrap();
    let status = repository
        .key_rotation_status(administrator, Some(id))
        .await
        .unwrap();
    assert_eq!(status.error_code.as_deref(), Some("forbidden"));
    assert!(repository.next_key_rotation().await.unwrap().is_none());
    repository
        .resume_key_rotation(administrator, id, REASON)
        .await
        .unwrap()
}

async fn abandoned_claim_rolls_back_for_second_pool(
    first: &PostgresPersistence,
    second: &PostgresPersistence,
    administrator: KeyLifecycleAuthority,
    id: linex_domain::CredentialKeyRotationId,
) {
    let scope = administrator.scope(PlatformScope::Global);
    let mut abandoned = crate::context::begin_test_context(
        first.test_pool(),
        "platform_global",
        String::new(),
        String::new(),
        "",
        scope.administrator_id().to_string(),
        scope.correlation_id().to_string(),
    )
    .await
    .unwrap();
    // This intermediate write owns the same row fence as a production batch.
    // Dropping the connection's transaction simulates losing its process.
    sqlx::query("UPDATE linex.credential_key_rotations SET envelopes_rotated = envelopes_rotated + 8 WHERE id = $1")
        .bind(id.as_uuid())
        .execute(&mut *abandoned)
        .await.unwrap();
    assert!(
        !second
            .advance_key_rotation(administrator, id, &Rekey { authentic: true })
            .await
            .unwrap()
    );
    drop(abandoned);
    let state = second
        .key_rotation_status(administrator, Some(id))
        .await
        .unwrap();
    assert_eq!(state.state, "running");
    assert_eq!(state.envelopes_rotated, 0);
}

async fn check_failed_inventory(
    repository: &PostgresPersistence,
    migration_url: &str,
    admin: KeyLifecycleAuthority,
    id: linex_domain::CredentialKeyRotationId,
    version: CredentialVersionId,
    evidence: BackupEvidence,
) {
    let mut migration = migration_connection(migration_url).await;
    migration
        .execute(
            "ALTER TABLE linex.plane_credential_versions
        DROP CONSTRAINT plane_credential_versions_key_version_fkey",
        )
        .await
        .unwrap();
    assert_eq!(
        repository
            .retire_credential_key(admin, id, evidence, REASON)
            .await,
        Err(KeyLifecycleFailure::Unavailable)
    );
    migration
        .execute(
            "ALTER TABLE linex.plane_credential_versions
        ADD CONSTRAINT plane_credential_versions_key_version_fkey
        FOREIGN KEY (key_version) REFERENCES linex.credential_key_references(key_version)",
        )
        .await
        .unwrap();

    let mut tx = migration.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.plane_credential_versions NO FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("UPDATE linex.plane_credential_versions SET key_version=$2 WHERE id=$1")
        .bind(version.as_uuid())
        .bind(OLD)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.execute("ALTER TABLE linex.plane_credential_versions FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        repository
            .retire_credential_key(admin, id, evidence, REASON)
            .await,
        Err(KeyLifecycleFailure::LiveReference)
    );
    assert_eq!(
        repository.required_key_versions().await.unwrap(),
        vec![OLD, NEW]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn postgres_m5_1_contract() {
    let runtime_url = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    let migration_url = required_test_url("LINEX_TEST_DATABASE_MIGRATION_URL");
    reset_schema(&migration_url).await;
    let mut migration = migration_connection(&migration_url).await;
    embedded_migrator()
        .run_to(23, &mut migration)
        .await
        .unwrap();
    drop(migration);
    let first = pool(&runtime_url);
    let second = pool(&runtime_url);
    let (admin, owner, version) = provision_legacy(&first, &migration_url).await;
    let mut migration = migration_connection(&migration_url).await;
    embedded_migrator()
        .run_to(24, &mut migration)
        .await
        .unwrap();
    drop(migration);
    check_pre_codex_writer_gate(&first, admin).await;
    migrate(&runtime_url, &migration_url).await;
    assert_eq!(first.readiness().await, ReadinessState::Ready);
    let mut gate =
        crate::context::begin_platform(first.test_pool(), admin.scope(PlatformScope::Global))
            .await
            .unwrap();
    let active: String = sqlx::query_scalar(
        "SELECT key_version FROM linex.credential_key_write_gate WHERE singleton",
    )
    .fetch_one(&mut *gate)
    .await
    .unwrap();
    assert_eq!(active, OLD);
    gate.rollback().await.unwrap();
    assert_eq!(first.required_key_versions().await.unwrap(), vec![OLD]);
    check_tenant_scope(&first, admin, owner).await;
    check_bounded_inventory_plans(&first, admin, owner.organization_id()).await;

    let mut writer = crate::context::begin_member(first.test_pool(), owner.member())
        .await
        .unwrap();
    crate::key_lifecycle::admit_credential_write(&mut writer, OLD)
        .await
        .unwrap();
    let cutover = second.start_key_rotation(admin, OLD, NEW, REASON, &Rekey { authentic: true });
    tokio::pin!(cutover);
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut cutover)
            .await
            .is_err()
    );
    writer.commit().await.unwrap();
    let id = cutover.await.unwrap();
    let mut stale = crate::context::begin_member(first.test_pool(), owner.member())
        .await
        .unwrap();
    assert_eq!(
        crate::key_lifecycle::admit_credential_write(&mut stale, OLD).await,
        Err(TenancyFailure::Unavailable)
    );
    stale.rollback().await.unwrap();

    abandoned_claim_rolls_back_for_second_pool(&first, &second, admin, id).await;
    let id = reject_after_allowlist_revocation(&second, admin, id).await;
    assert!(
        first
            .advance_key_rotation(admin, id, &Rekey { authentic: false })
            .await
            .unwrap()
    );
    let blocked = first.key_rotation_status(admin, Some(id)).await.unwrap();
    assert_eq!(blocked.error_code.as_deref(), Some("credential_unreadable"));
    assert_eq!(blocked.envelopes_rotated, 0);
    let successor = second.resume_key_rotation(admin, id, REASON).await.unwrap();
    assert!(
        !first
            .advance_key_rotation(admin, id, &Rekey { authentic: true })
            .await
            .unwrap()
    );
    for _ in 0..4 {
        second
            .advance_key_rotation(admin, successor, &Rekey { authentic: true })
            .await
            .unwrap();
    }
    let verified = first
        .key_rotation_status(admin, Some(successor))
        .await
        .unwrap();
    assert_eq!(verified.state, "verified");
    assert_eq!(verified.envelopes_rotated, 1);
    let evidence = BackupEvidence {
        evidence_id: CorrelationId::generate(),
        kind: BackupEvidenceKind::SeparateRecovery,
        covered_through: verified.live_verified_at.unwrap(),
    };
    check_failed_inventory(&second, &migration_url, admin, successor, version, evidence).await;

    first.close().await;
    second.close().await;
    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
}

async fn check_pre_codex_writer_gate(
    repository: &PostgresPersistence,
    admin: KeyLifecycleAuthority,
) {
    let mut tx =
        crate::context::begin_platform(repository.test_pool(), admin.scope(PlatformScope::Global))
            .await
            .unwrap();
    sqlx::query("UPDATE linex.credential_key_write_gate SET key_version=$1 WHERE singleton")
        .bind(OLD)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}
