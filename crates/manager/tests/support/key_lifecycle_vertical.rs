//! The real envelope, credential writers and PostgreSQL lifecycle converge
//! without rebinding the provider, setup and operation records.

use super::*;
use linex_application::{
    AuthenticatedIdentityRepository, ProtocolSecret,
    connections::{
        ConnectionRepository, CredentialBinding, CredentialEncryption, CredentialType,
        EncryptedCredential, EncryptionFailure,
    },
    key_lifecycle::{
        BackupEvidence, BackupEvidenceKind, CredentialRekey, KeyLifecycleAuthority,
        KeyLifecycleFailure, RotationReason,
    },
};
use linex_domain::{CredentialKeyRotationId, CredentialVersionId, ProviderConnectionId};
use sqlx::{Connection, PgConnection, Row};
use std::{
    fs,
    io::Write as _,
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::{Mutex, mpsc},
    time::Duration,
};

const SOURCE: &str = "vertical-v1";
const DESTINATION: &str = "vertical-v2";
const REASON: RotationReason = RotationReason::ScheduledRotation;

struct MountedKeys {
    active: &'static str,
    keep_source: bool,
}

impl EnvironmentSource for MountedKeys {
    fn entries(&self) -> Vec<(OsString, OsString)> {
        let active_path = if self.active == SOURCE {
            "/source"
        } else {
            "/destination"
        };
        let mut entries = vec![
            ("LINEX_ENVIRONMENT", "test"),
            ("LINEX_ENCRYPTION_ACTIVE_KEY_VERSION", self.active),
            ("LINEX_ENCRYPTION_ACTIVE_KEY_FILE", active_path),
        ];
        if self.active == SOURCE {
            entries.push((
                "LINEX_ENCRYPTION_PREVIOUS_KEY_FILES",
                "vertical-v2=/destination",
            ));
        } else if self.keep_source {
            entries.push(("LINEX_ENCRYPTION_PREVIOUS_KEY_FILES", "vertical-v1=/source"));
        }
        entries
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect()
    }
}

impl SecretReader for MountedKeys {
    fn read_bounded(&self, path: &Path, _: usize) -> io::Result<Vec<u8>> {
        Ok(vec![
            if path == Path::new("/source") {
                0x37
            } else {
                0x59
            };
            32
        ])
    }
}

impl MountedKeys {
    fn keyring(&self) -> Keyring {
        let config = ManagerConfig::load(self, self).unwrap().config;
        Keyring::from_config(config.encryption.as_ref().unwrap()).unwrap()
    }
}

struct InventoryItem {
    family: CredentialType,
    row_id: String,
    binding: CredentialBinding,
    envelope: EncryptedCredential,
    pinned: Vec<String>,
}

async fn inventory(org: OrganizationId) -> Vec<InventoryItem> {
    let url = std::env::var("LINEX_TEST_DATABASE_MIGRATION_URL").unwrap();
    let mut connection = PgConnection::connect(&url).await.unwrap();
    let mut tx = connection.begin().await.unwrap();
    // The disposable fixture uses owner-only DDL inside the rolled-back
    // transaction for an independent before/after snapshot of every envelope.
    for statement in [
        "ALTER TABLE linex.plane_credential_versions NO FORCE ROW LEVEL SECURITY",
        "ALTER TABLE linex.plane_connections NO FORCE ROW LEVEL SECURITY",
        "ALTER TABLE linex.project_webhook_versions NO FORCE ROW LEVEL SECURITY",
        "ALTER TABLE linex.project_webhooks NO FORCE ROW LEVEL SECURITY",
        "ALTER TABLE linex.github_connection_operations NO FORCE ROW LEVEL SECURITY",
        "ALTER TABLE linex.codex_credential_versions NO FORCE ROW LEVEL SECURITY",
        "ALTER TABLE linex.codex_credential_heads NO FORCE ROW LEVEL SECURITY",
        "ALTER TABLE linex.codex_device_attempts NO FORCE ROW LEVEL SECURITY",
    ] {
        sqlx::query(statement).execute(&mut *tx).await.unwrap();
    }
    let queries = [
        (CredentialType::TicketApiKey,
         "SELECT v.id::text, v.connection_id::text AS resource, v.id::text AS record,
            v.algorithm, v.key_version, v.nonce, v.ciphertext,
            ARRAY[c.current_version_id::text, c.revision::text, (c.removed_at IS NOT NULL)::text] AS pins
          FROM linex.plane_credential_versions v JOIN linex.plane_connections c
          ON (c.organization_id,c.id)=(v.organization_id,v.connection_id)
          WHERE v.organization_id=$1 ORDER BY v.id"),
        (CredentialType::TicketWebhookSecret,
         "SELECT v.id::text, v.project_id::text AS resource, v.id::text AS record,
            v.algorithm, v.key_version, v.nonce, v.ciphertext,
            ARRAY[h.current_version_id::text,v.number::text,v.author_user_id::text] AS pins
          FROM linex.project_webhook_versions v JOIN linex.project_webhooks h
          ON (h.organization_id,h.project_id)=(v.organization_id,v.project_id)
          WHERE v.organization_id=$1 ORDER BY v.id"),
        (CredentialType::GitAppAuthorizationMaterial,
         "SELECT id::text, connection_id::text AS resource, material_id::text AS record,
            algorithm, key_version, nonce, ciphertext,
            ARRAY[state,fence::text,created_at::text,expires_at::text] AS pins
          FROM linex.github_connection_operations WHERE organization_id=$1 AND key_version IS NOT NULL ORDER BY id"),
        (CredentialType::CodexApiKey,
         "SELECT v.id::text, v.organization_id::text AS resource, v.id::text AS record,
            v.algorithm, v.key_version, v.nonce, v.ciphertext,
            ARRAY[v.kind,v.created_at::text,h.active_version_id::text,h.revision::text] AS pins
          FROM linex.codex_credential_versions v JOIN linex.codex_credential_heads h USING (organization_id)
          WHERE v.organization_id=$1 AND v.kind='api_key' ORDER BY v.id"),
        (CredentialType::CodexChatGpt,
         "SELECT v.id::text, v.organization_id::text AS resource, v.id::text AS record,
            v.algorithm, v.key_version, v.nonce, v.ciphertext,
            ARRAY[v.kind,v.created_at::text,h.active_version_id::text,h.revision::text] AS pins
          FROM linex.codex_credential_versions v JOIN linex.codex_credential_heads h USING (organization_id)
          WHERE v.organization_id=$1 AND v.kind='chatgpt' ORDER BY v.id"),
        (CredentialType::CodexDeviceChallenge,
         "SELECT id::text, organization_id::text AS resource, id::text AS record,
            algorithm, key_version, nonce, ciphertext,
            ARRAY[state,expected_revision::text,lease_owner::text,expires_at::text] AS pins
          FROM linex.codex_device_attempts WHERE organization_id=$1 AND key_version IS NOT NULL ORDER BY id"),
    ];
    let mut results = Vec::new();
    for (family, query) in queries {
        let rows = sqlx::query(query)
            .bind(org.as_uuid())
            .fetch_all(&mut *tx)
            .await
            .unwrap();
        results.extend(rows.into_iter().map(|row| {
            InventoryItem {
                family,
                row_id: row.get("id"),
                binding: CredentialBinding {
                    organization_id: org,
                    connection_id: row
                        .get::<String, _>("resource")
                        .parse::<ProviderConnectionId>()
                        .unwrap(),
                    version_id: row
                        .get::<String, _>("record")
                        .parse::<CredentialVersionId>()
                        .unwrap(),
                    credential_type: family,
                },
                envelope: EncryptedCredential {
                    algorithm: row.get("algorithm"),
                    key_version: row.get("key_version"),
                    nonce: row.get("nonce"),
                    ciphertext: row.get("ciphertext"),
                },
                pinned: row.get("pins"),
            }
        }));
    }
    tx.rollback().await.unwrap();
    results
}

async fn authority(
    f: &Fixture,
    actor: UserId,
) -> Result<KeyLifecycleAuthority, KeyLifecycleFailure> {
    let user =
        AuthenticatedUserContext::from_authenticated_session(actor, CorrelationId::generate());
    let identity = f.p.get_current(user).await.unwrap();
    KeyLifecycleAuthority::authorize(user, &identity, &BTreeSet::from([44_001]))
}

async fn pending_github(f: &Fixture, installation: &str, idempotency: &str) -> Reply {
    let created = send(
        &f.app,
        "POST",
        &f.path(),
        &f.owner,
        Some(json!({"installation_id":installation,"display_name":"Pending rotation fixture"})),
        &[("Idempotency-Key", idempotency)],
    )
    .await;
    assert_eq!(created.status, StatusCode::ACCEPTED);
    assert_eq!(created.body["operation"]["state"], "pending");
    created
}

async fn deny_old_writer(f: &Fixture, idempotency: &str) {
    let path = format!("/api/v1/organizations/{}/connections/plane", f.org);
    let response = send(
        &f.app,
        "POST",
        &path,
        &f.owner,
        Some(
            json!({"display_name":"Old writer fixture","workspace_slug":"ingress-team",
          "api_key":"synthetic-key-lifecycle-old-writer-canary"}),
        ),
        &[("Idempotency-Key", idempotency)],
    )
    .await;
    assert_eq!(response.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(!response.body.to_string().contains("old-writer-canary"));
}

fn runtime_replica() -> PostgresPersistence {
    let url = std::env::var("LINEX_TEST_DATABASE_RUNTIME_URL").unwrap();
    PostgresPersistence::connect_lazy(
        RuntimeDatabaseOptions::parse(&url, ConnectionSecurity::Production).unwrap(),
        RuntimePoolConfig::new(4).unwrap(),
    )
    .unwrap()
}

struct OperatorFiles(PathBuf);

impl OperatorFiles {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("linex-rotation-{}", CorrelationId::generate()));
        fs::create_dir(&path).unwrap();
        let files = Self(path);
        fs::write(files.0.join("source"), [0x37; 32]).unwrap();
        fs::write(files.0.join("destination"), [0x59; 32]).unwrap();
        files
    }

    fn manager(&self, active: &str, previous: String) -> Command {
        let source = self.0.join("source");
        let active_file = if active == SOURCE {
            source
        } else {
            self.0.join("destination")
        };
        let mut command = Command::new(env!("CARGO_BIN_EXE_linex-manager"));
        command
            .env_clear()
            .env("LINEX_ENVIRONMENT", "test")
            .env("LINEX_PLATFORM_ADMIN_GITHUB_IDS", "44001")
            .env(
                "LINEX_DATABASE_URL",
                std::env::var("LINEX_TEST_DATABASE_RUNTIME_URL").unwrap(),
            )
            .env("LINEX_ENCRYPTION_ACTIVE_KEY_VERSION", active)
            .env("LINEX_ENCRYPTION_ACTIVE_KEY_FILE", active_file)
            .env("LINEX_ENCRYPTION_PREVIOUS_KEY_FILES", previous);
        command
    }

    fn run(&self, cookie: &str, arguments: &[&str]) -> Output {
        let mut child = self
            .manager(
                SOURCE,
                format!(
                    "{DESTINATION}={},test-key-v1={}",
                    self.0.join("destination").display(),
                    self.0.join("source").display()
                ),
            )
            .arg("key-lifecycle")
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (_, opaque) = cookie.split_once('=').unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(opaque.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(!String::from_utf8_lossy(&output.stdout).contains(opaque));
        assert!(!String::from_utf8_lossy(&output.stderr).contains(opaque));
        output
    }

    async fn assert_unstaged_startup_fails(&self) {
        let mut manager = tokio::process::Command::from(self.manager(
            SOURCE,
            format!("test-key-v1={}", self.0.join("source").display()),
        ));
        manager
            .arg("serve")
            .env("LINEX_BIND_ADDR", "127.0.0.1:0")
            .kill_on_drop(true);
        let stopped = tokio::time::timeout(Duration::from_secs(10), manager.output())
            .await
            .unwrap()
            .unwrap();
        assert!(!stopped.status.success());
        assert!(
            String::from_utf8_lossy(&stopped.stderr)
                .contains("credential encryption keyring unavailable"),
            "unstaged replica must refuse startup when the destination key becomes required"
        );
    }
}

impl Drop for OperatorFiles {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn start_as_platform_admin(f: &Fixture) -> (CredentialKeyRotationId, KeyLifecycleAuthority) {
    let files = OperatorFiles::new();
    let args = ["start", SOURCE, DESTINATION, REASON.as_str()];
    let denied = files.run(&f.owner, &args);
    assert!(!denied.status.success());
    assert_eq!(
        String::from_utf8_lossy(&denied.stderr).trim(),
        "linex-manager startup failed: forbidden"
    );
    let accepted = files.run(&f.admin, &args);
    assert!(
        accepted.status.success(),
        "authorized lifecycle command was rejected"
    );
    let result: Value = serde_json::from_slice(&accepted.stdout).unwrap();
    let id = result["rotation_id"].as_str().unwrap().parse().unwrap();
    files.assert_unstaged_startup_fails().await;
    let dispatch = f.p.next_key_rotation().await.unwrap().unwrap();
    assert_eq!(dispatch.id, id);
    assert_eq!(dispatch.actor, f.scoped_admin.administrator_id());
    let authority = KeyLifecycleAuthority::reauthorize(
        dispatch.actor,
        GitHubUserId::new(dispatch.github_user_id).unwrap(),
        dispatch.correlation,
        &BTreeSet::from([44_001]),
    )
    .unwrap();
    (id, authority)
}

struct ConsumeBeforeCas {
    keyring: Keyring,
    record: CredentialVersionId,
    loaded: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    consumed: Mutex<mpsc::Receiver<()>>,
}

impl CredentialRekey for ConsumeBeforeCas {
    fn supports(&self, version: &str) -> bool {
        self.keyring.supports(version)
    }

    fn rekey(
        &self,
        binding: CredentialBinding,
        source: &EncryptedCredential,
        destination: &str,
    ) -> Result<EncryptedCredential, EncryptionFailure> {
        if binding.version_id == self.record {
            let until_we_consume = self
                .loaded
                .lock()
                .unwrap()
                .take()
                .expect("rotation loaded the consumed envelope twice");
            until_we_consume
                .send(())
                .expect("concurrent callback receiver remains live");
            tokio::task::block_in_place(|| {
                self.consumed
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(45))
                    .expect("concurrent GitHub callback did not finish");
            });
        }
        let result = self.keyring.rekey(binding, source, destination);
        assert!(
            result.is_ok(),
            "fixture envelope did not authenticate for {}",
            binding.credential_type.as_str()
        );
        result
    }
}

async fn finish_after_concurrent_github_consumption(
    f: &Fixture,
    id: CredentialKeyRotationId,
    admin: KeyLifecycleAuthority,
    keyring: Keyring,
    pending: &Reply,
    record: CredentialVersionId,
) -> Arc<PostgresPersistence> {
    let peer = Arc::new(runtime_replica());
    let worker = peer.clone();
    let (loaded, waiting) = tokio::sync::oneshot::channel();
    let (notify, consumed) = mpsc::channel();
    let rekey = ConsumeBeforeCas {
        keyring,
        record,
        loaded: Mutex::new(Some(loaded)),
        consumed: Mutex::new(consumed),
    };
    let rotation = tokio::spawn(async move {
        for _ in 0..64 {
            if !worker
                .advance_key_rotation(admin, id, &rekey)
                .await
                .unwrap()
            {
                break;
            }
        }
    });
    tokio::time::timeout(Duration::from_secs(15), waiting)
        .await
        .unwrap()
        .unwrap();
    let cookie = format!("{}; {}", f.owner, app_cookie(pending));
    let callback = callback_path(pending);
    let reply = send(&f.app, "GET", &callback, &cookie, None, &[]).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert!(
        reply.headers["location"]
            .to_str()
            .unwrap()
            .contains("operation_id="),
        "callback did not claim the selected authorization"
    );
    notify.send(()).unwrap();
    rotation.await.unwrap();
    peer
}

pub(super) async fn rotation_preserves_all_families_and_stable_pins(f: &Fixture) {
    use KeyLifecycleFailure::Forbidden;

    let concurrent = pending_github(f, "125", "github-rotation-consumed").await;
    pending_github(f, "124", "github-rotation-pending").await;
    let consumed_id = concurrent.body["operation"]["id"].as_str().unwrap();
    assert_eq!(authority(f, f.owner_user).await.unwrap_err(), Forbidden);
    let mut before = inventory(f.org).await;
    let consumed = before
        .iter()
        .position(|item| item.row_id == consumed_id)
        .unwrap();
    let consumed_record = before.remove(consumed).binding.version_id;
    for family in [
        CredentialType::TicketApiKey,
        CredentialType::TicketWebhookSecret,
        CredentialType::GitAppAuthorizationMaterial,
        CredentialType::CodexApiKey,
        CredentialType::CodexChatGpt,
        CredentialType::CodexDeviceChallenge,
    ] {
        assert!(before.iter().any(|item| item.family == family));
    }
    let staged = MountedKeys {
        active: SOURCE,
        keep_source: true,
    }
    .keyring();
    for item in &before {
        assert!(
            staged.decrypt(item.binding, &item.envelope).is_ok(),
            "existing {} envelope did not open before activation",
            item.family.as_str()
        );
    }
    let switched = MountedKeys {
        active: DESTINATION,
        keep_source: true,
    }
    .keyring();
    let new_only = MountedKeys {
        active: DESTINATION,
        keep_source: false,
    }
    .keyring();
    let (id, admin) = start_as_platform_admin(f).await;
    deny_old_writer(f, "rotation-old-write-1").await;
    assert!(f.p.advance_key_rotation(admin, id, &staged).await.unwrap());
    let peer = finish_after_concurrent_github_consumption(
        f,
        id,
        admin,
        switched,
        &concurrent,
        consumed_record,
    )
    .await;
    let complete = f.p.key_rotation_status(admin, Some(id)).await.unwrap();
    assert_eq!(
        complete.state, "verified",
        "safe rotation error: {:?}",
        complete.error_code
    );
    assert!(usize::try_from(complete.envelopes_rotated).unwrap() >= before.len());
    let verified = complete.live_verified_at.unwrap();
    retire_after_backup_proof(peer, admin, id, verified, &before).await;
    deny_old_writer(f, "rotation-old-write-2").await;
    let after = inventory(f.org).await;
    assert_rotated_inventory(&before, after, &staged, &new_only);
}

async fn retire_after_backup_proof(
    peer: Arc<PostgresPersistence>,
    admin: KeyLifecycleAuthority,
    id: CredentialKeyRotationId,
    verified: linex_domain::UtcTimestamp,
    inventory: &[InventoryItem],
) {
    use linex_manager::{
        database::PostgresReadinessProbe,
        http::health::{ProbeStatus, ReadinessProbe},
    };
    let mut mounted = peer.required_key_versions().await.unwrap();
    let previous_size = mounted.len();
    mounted.retain(|version| version != SOURCE);
    assert!(mounted.len() < previous_size);
    let probe = PostgresReadinessProbe::from_shared(peer.clone()).with_key_versions(mounted);
    assert_eq!(probe.check().await, ProbeStatus::Unhealthy);
    let evidence = BackupEvidence {
        evidence_id: CorrelationId::generate(),
        kind: BackupEvidenceKind::AgedOut,
        covered_through: verified,
    };
    assert_eq!(
        peer.retire_credential_key(admin, id, evidence, REASON)
            .await,
        Err(KeyLifecycleFailure::BackupEvidenceInsufficient)
    );
    assert!(
        peer.required_key_versions()
            .await
            .unwrap()
            .iter()
            .any(|version| version == SOURCE)
    );
    let separate_recovery = BackupEvidence {
        kind: BackupEvidenceKind::SeparateRecovery,
        ..evidence
    };
    for family in [
        CredentialType::CodexChatGpt,
        CredentialType::CodexDeviceChallenge,
    ] {
        let row = inventory.iter().find(|row| row.family == family).unwrap();
        inject_key_reference(family, &row.row_id, SOURCE).await;
        assert_eq!(
            peer.retire_credential_key(admin, id, separate_recovery, REASON)
                .await,
            Err(KeyLifecycleFailure::LiveReference)
        );
        inject_key_reference(family, &row.row_id, DESTINATION).await;
    }
    peer.retire_credential_key(admin, id, separate_recovery, REASON)
        .await
        .unwrap();
    assert!(
        !peer
            .required_key_versions()
            .await
            .unwrap()
            .iter()
            .any(|version| version == SOURCE)
    );
    assert_eq!(probe.check().await, ProbeStatus::Healthy);
}

async fn inject_key_reference(family: CredentialType, row: &str, version: &str) {
    let (bypass, update, restore) = match family {
        CredentialType::CodexChatGpt => (
            "ALTER TABLE linex.codex_credential_versions NO FORCE ROW LEVEL SECURITY",
            "UPDATE linex.codex_credential_versions SET key_version=$2 WHERE id=$1::uuid",
            "ALTER TABLE linex.codex_credential_versions FORCE ROW LEVEL SECURITY",
        ),
        CredentialType::CodexDeviceChallenge => (
            "ALTER TABLE linex.codex_device_attempts NO FORCE ROW LEVEL SECURITY",
            "UPDATE linex.codex_device_attempts SET key_version=$2 WHERE id=$1::uuid",
            "ALTER TABLE linex.codex_device_attempts FORCE ROW LEVEL SECURITY",
        ),
        _ => panic!("expected a Codex envelope family"),
    };
    let url = std::env::var("LINEX_TEST_DATABASE_MIGRATION_URL").unwrap();
    let mut connection = PgConnection::connect(&url).await.unwrap();
    let mut tx = connection.begin().await.unwrap();
    sqlx::query(bypass).execute(&mut *tx).await.unwrap();
    let result = sqlx::query(update)
        .bind(row)
        .bind(version)
        .execute(&mut *tx)
        .await
        .unwrap();
    assert_eq!(result.rows_affected(), 1);
    sqlx::query(restore).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
}

fn assert_rotated_inventory(
    before: &[InventoryItem],
    after: Vec<InventoryItem>,
    staged: &Keyring,
    new_only: &Keyring,
) {
    assert_eq!(before.len(), after.len());
    for (previous, current) in before.iter().zip(after) {
        assert_eq!(previous.row_id, current.row_id);
        assert_eq!(previous.binding, current.binding);
        assert_eq!(previous.pinned, current.pinned);
        assert_eq!(current.envelope.key_version, DESTINATION);
        let nonce_changed = previous.envelope.nonce != current.envelope.nonce;
        assert!(nonce_changed, "credential rotation reused a nonce");
        let old: ProtocolSecret = staged
            .decrypt(previous.binding, &previous.envelope)
            .unwrap();
        let new: ProtocolSecret = new_only
            .decrypt(current.binding, &current.envelope)
            .unwrap();
        assert!(
            old.expose() == new.expose(),
            "credential value changed across rotation"
        );
    }
}
