use std::{collections::HashMap, sync::Mutex};

use super::{transitions::*, *};
use linex_application::{
    codex_credentials::{
        CodexCredentialRepository, CredentialCandidate, CredentialMetadata, binding,
        execution::{
            CredentialUseFailure, ExecutionCredentialRepository, ExecutionCredentialScope,
            RateObservation, RefreshDisposition, UsageObservation,
        },
    },
    connections::{
        ConnectionAuthority, ConnectionHealth, CredentialBinding, CredentialEncryption,
        EncryptedCredential, EncryptionFailure,
    },
    key_lifecycle::{
        BackupEvidence, BackupEvidenceKind, CredentialRekey, KeyLifecycleAuthority, RotationReason,
    },
    ports::providers::{CodexRefreshValidator, ExternalId},
    workflow::transitions::{CurrentTaskTicket, VerifiedExecutionFact, VerifiedTaskSignal},
};
use linex_domain::{CredentialVersionId, GitHubUserId, UtcTimestamp};

const ORIGINAL: &[u8] = b"synthetic-initial-chatgpt-credential-canary";
const WINNER_A: &[u8] = b"synthetic-refresh-material-a-canary";
const WINNER_B: &[u8] = b"synthetic-refresh-material-b-canary";
const OLD: &str = "execution-test-source";
const NEW: &str = "execution-test-destination";

type TestEnvelope = (CredentialBinding, Vec<u8>, String);

#[derive(Default)]
struct KeyFixture {
    envelopes: Mutex<HashMap<Vec<u8>, TestEnvelope>>,
}

struct Key<'a> {
    fixture: &'a KeyFixture,
    write: &'static str,
}

impl CredentialEncryption for Key<'_> {
    fn encrypt(
        &self,
        binding: CredentialBinding,
        plaintext: &ProtocolSecret,
    ) -> Result<EncryptedCredential, EncryptionFailure> {
        let id = DomainEventId::generate().as_uuid();
        let fingerprint = Sha256::digest(id.as_bytes()).to_vec();
        self.fixture.envelopes.lock().unwrap().insert(
            fingerprint.clone(),
            (binding, plaintext.expose().to_vec(), self.write.to_owned()),
        );
        Ok(EncryptedCredential {
            key_version: self.write.to_owned(),
            algorithm: "AES-256-GCM".to_owned(),
            nonce: id.as_bytes()[4..].to_vec(),
            ciphertext: fingerprint,
        })
    }

    fn decrypt(
        &self,
        binding: CredentialBinding,
        envelope: &EncryptedCredential,
    ) -> Result<ProtocolSecret, EncryptionFailure> {
        let entries = self.fixture.envelopes.lock().unwrap();
        let (expected, value, key) = entries.get(&envelope.ciphertext).ok_or(EncryptionFailure)?;
        if *expected != binding || *key != envelope.key_version {
            return Err(EncryptionFailure);
        }
        Ok(ProtocolSecret::new(value.clone()))
    }

    fn key_versions(&self) -> Vec<String> {
        vec![OLD.to_owned(), NEW.to_owned()]
    }
}

impl CodexRefreshValidator for KeyFixture {
    fn same_account(&self, current: &ProtocolSecret, candidate: &ProtocolSecret) -> bool {
        !current.expose().is_empty() && candidate.expose().starts_with(b"synthetic-")
    }
}

impl CredentialRekey for KeyFixture {
    fn supports(&self, version: &str) -> bool {
        matches!(version, OLD | NEW)
    }

    fn rekey(
        &self,
        binding: CredentialBinding,
        envelope: &EncryptedCredential,
        destination: &str,
    ) -> Result<EncryptedCredential, EncryptionFailure> {
        assert_eq!(destination, NEW);
        let key = Key {
            fixture: self,
            write: NEW,
        };
        let material = key.decrypt(binding, envelope)?;
        key.encrypt(binding, &material)
    }
}

async fn connect(f: &Fixture, keys: &Key<'_>, revision: i64, data: &[u8]) -> CredentialVersionId {
    let version = CredentialVersionId::generate();
    let metadata = CredentialMetadata::ChatGpt {
        masked_identity: "s•••".to_owned(),
        plan: "plus".to_owned(),
    };
    let envelope = keys
        .encrypt(
            binding(
                f.owner.organization_id(),
                version,
                metadata.kind().credential_type(),
            )
            .unwrap(),
            &ProtocolSecret::new(data.to_vec()),
        )
        .unwrap();
    f.first
        .activate_credential(
            ConnectionAuthority::Owner(f.owner),
            revision,
            CredentialCandidate {
                version,
                metadata,
                envelope,
            },
        )
        .await
        .unwrap();
    version
}

async fn assign(f: &Fixture, key: &str) -> (ExecutionCredentialScope, TaskStatus) {
    let queued = new_task(f, key).await;
    let eligible = applied(
        observe(
            f,
            queued,
            VerifiedTaskSignal::Scheduling(TaskScheduling::ELIGIBLE),
        )
        .await,
    );
    let trigger = ExternalId::new("execution-test-trigger").unwrap();
    let item = work_item(f, key, &trigger);
    let seed = f.execution(eligible.id, eligible.revision);
    let execution = seed.id;
    let started = applied(
        observe(
            f,
            eligible,
            VerifiedTaskSignal::Claim {
                seed,
                ticket: CurrentTaskTicket {
                    item: &item,
                    trigger_label: &trigger,
                    automation_identity: None,
                    project_revision: project_revision(f, eligible.project_id).await,
                    task_revision: eligible.revision,
                },
            },
        )
        .await,
    );
    let pending = f
        .first
        .reconstruct_execution(f.source, started.id, execution)
        .await
        .unwrap();
    let assignment = DomainEventId::generate();
    let assigned = f
        .append(
            started.id,
            execution,
            pending,
            ExecutionAppend::Epoch {
                id: assignment,
                revoked: false,
            },
        )
        .await;
    let task = f.first.task_status(f.view, started.id).await.unwrap();
    let assessing = applied(
        apply_execution_fact(
            f,
            task,
            execution,
            VerifiedExecutionFact::WorkerSelfCheckAndCheckout,
        )
        .await,
    );
    (
        ExecutionCredentialScope {
            organization: f.owner.organization_id(),
            project: assessing.project_id,
            task: assessing.id,
            execution,
            assignment,
            fence: assigned.fence,
            correlation: CorrelationId::generate(),
        },
        assessing,
    )
}

async fn pinned_checkout_competing_refresh_and_retry(f: &Fixture, keys: &Key<'_>) {
    let original = connect(f, keys, 1, ORIGINAL).await;
    let (a, _) = assign(f, "codex-refresh-first").await;
    let (b, _) = assign(f, "codex-refresh-second").await;
    let (c, _) = assign(f, "codex-pin-after-replacement").await;
    let newest = connect(f, keys, 2, b"synthetic-replacement-credential-canary").await;
    for denied in [
        ExecutionCredentialScope {
            organization: f.other.organization_id(),
            ..a
        },
        ExecutionCredentialScope {
            execution: b.execution,
            ..a
        },
        ExecutionCredentialScope {
            fence: a.fence + 1,
            ..a
        },
        ExecutionCredentialScope {
            assignment: DomainEventId::generate(),
            ..a
        },
    ] {
        assert_eq!(
            f.second.checkout(denied, keys).await.unwrap_err(),
            CredentialUseFailure::AssignmentUnavailable
        );
    }
    let left = f.first.checkout(a, keys).await.unwrap();
    let right = f.second.checkout(b, keys).await.unwrap();
    assert_eq!(left.checked_out.version, original);
    assert_eq!(right.material.expose(), ORIGINAL);
    assert!(!format!("{left:?}").contains(std::str::from_utf8(ORIGINAL).unwrap()));
    let (written_a, written_b) = tokio::join!(
        f.first.save_refresh(
            left.checked_out,
            ProtocolSecret::new(WINNER_A.to_vec()),
            keys.fixture,
            keys
        ),
        f.second.save_refresh(
            right.checked_out,
            ProtocolSecret::new(WINNER_B.to_vec()),
            keys.fixture,
            keys
        ),
    );
    let (stale, winning) = match (written_a.unwrap(), written_b.unwrap()) {
        (RefreshDisposition::Stored, RefreshDisposition::Superseded) => {
            (right.checked_out, WINNER_A)
        }
        (RefreshDisposition::Superseded, RefreshDisposition::Stored) => {
            (left.checked_out, WINNER_B)
        }
        result => panic!("unexpected refresh race {result:?}"),
    };
    let still_pinned = f.second.checkout(c, keys).await.unwrap();
    assert_eq!(still_pinned.checked_out.version, original);
    assert_eq!(still_pinned.checked_out.generation, 1);
    assert_eq!(still_pinned.material.expose(), winning);
    let retried = f.second.retry_after_stale_auth(stale, keys).await.unwrap();
    assert_eq!(retried.material.expose(), winning);
    assert_eq!(retried.checked_out.generation, 1);
    f.first
        .save_refresh(
            still_pinned.checked_out,
            ProtocolSecret::new(b"synthetic-next-generation".to_vec()),
            keys.fixture,
            keys,
        )
        .await
        .unwrap();
    let restarted = setup_contract::pool(&required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL"));
    assert_eq!(
        restarted
            .retry_after_stale_auth(retried.checked_out, keys)
            .await
            .unwrap_err(),
        CredentialUseFailure::AuthenticationFailed
    );
    assert_eq!(
        f.second
            .retry_after_stale_auth(stale, keys)
            .await
            .unwrap_err(),
        CredentialUseFailure::AssignmentUnavailable
    );
    let active = f
        .first
        .credential_status(ConnectionAuthority::Owner(f.owner))
        .await
        .unwrap()
        .current
        .unwrap();
    assert_eq!(active.version, newest);
    assert_eq!(active.health, ConnectionHealth::Healthy);
}

async fn delayed_rate_observation_and_reset(f: &Fixture, keys: &Key<'_>) {
    let (a, _) = assign(f, "credential-observation-older").await;
    let (b, _) = assign(f, "credential-observation-newer").await;
    let old = f.first.checkout(a, keys).await.unwrap();
    let new = f.second.checkout(b, keys).await.unwrap();
    let waiting = new_task(f, "credential-rate-wait").await;
    let other = new_task(f, "credential-capacity-wait").await;
    let capacity = TaskScheduling::paused(PauseReason::WaitingForCapacity, None);
    applied(
        observe(
            f,
            waiting,
            VerifiedTaskSignal::Scheduling(TaskScheduling::ELIGIBLE),
        )
        .await,
    );
    applied(observe(f, other, VerifiedTaskSignal::Scheduling(capacity)).await);
    let db_reset = sqlx::query_scalar("SELECT clock_timestamp() + interval '2 seconds'")
        .fetch_one(&f.first.pool)
        .await
        .unwrap();
    let resets_at = UtcTimestamp::from_offset_datetime(db_reset).unwrap();
    assert!(
        f.second
            .observe_use(
                new.checked_out,
                UsageObservation {
                    health: ConnectionHealth::RateLimited,
                    successful_use: false,
                    rate: RateObservation {
                        used_percent: Some(100),
                        resets_at: Some(resets_at),
                        limited: Some(true)
                    },
                }
            )
            .await
            .unwrap()
    );
    assert!(
        !f.first
            .observe_use(
                old.checked_out,
                UsageObservation {
                    health: ConnectionHealth::Healthy,
                    successful_use: true,
                    rate: RateObservation::default(),
                }
            )
            .await
            .unwrap()
    );
    f.first.reconcile_codex_queue().await.unwrap();
    assert_eq!(
        f.first
            .task_status(f.view, waiting.id)
            .await
            .unwrap()
            .scheduling,
        TaskScheduling::paused(PauseReason::CredentialRateLimited, Some(resets_at))
    );
    sqlx::query("SELECT pg_catalog.pg_sleep_until($1)")
        .bind(db_reset)
        .execute(&f.second.pool)
        .await
        .unwrap();
    f.second.reconcile_codex_queue().await.unwrap();
    assert_eq!(
        f.first
            .task_status(f.view, waiting.id)
            .await
            .unwrap()
            .scheduling,
        TaskScheduling::ELIGIBLE
    );
    assert_eq!(
        f.second
            .task_status(f.view, other.id)
            .await
            .unwrap()
            .scheduling,
        capacity
    );
    revoked_assignment_is_denied(f, a, keys).await;
}

async fn revoked_assignment_is_denied(f: &Fixture, a: ExecutionCredentialScope, keys: &Key<'_>) {
    let runtime = f
        .first
        .reconstruct_execution(f.source, a.task, a.execution)
        .await
        .unwrap();
    f.append(
        a.task,
        a.execution,
        runtime,
        ExecutionAppend::Epoch {
            id: DomainEventId::generate(),
            revoked: true,
        },
    )
    .await;
    assert_eq!(
        f.second.checkout(a, keys).await.unwrap_err(),
        CredentialUseFailure::AssignmentUnavailable
    );
}

async fn credential_test_fences_older_use(f: &Fixture, keys: &Key<'_>) {
    let (scope, _) = assign(f, "owner-check-orders-provider-observations").await;
    let older = f.first.checkout(scope, keys).await.unwrap();
    let authority = ConnectionAuthority::Owner(f.owner);
    let checkout = f
        .second
        .checkout_for_test(authority.clone(), 3)
        .await
        .unwrap();
    let rate = RateObservation {
        used_percent: Some(26),
        resets_at: None,
        limited: Some(false),
    };
    f.second
        .record_test(
            authority.clone(),
            3,
            checkout,
            linex_application::codex_credentials::CredentialCheck {
                health: ConnectionHealth::Healthy,
                rate,
            },
        )
        .await
        .unwrap();
    assert!(
        !f.first
            .observe_use(
                older.checked_out,
                UsageObservation {
                    health: ConnectionHealth::RateLimited,
                    successful_use: false,
                    rate: RateObservation {
                        used_percent: Some(100),
                        resets_at: None,
                        limited: Some(true)
                    },
                }
            )
            .await
            .unwrap()
    );
    let active = f
        .first
        .credential_status(authority)
        .await
        .unwrap()
        .current
        .unwrap();
    assert_eq!(active.health, ConnectionHealth::Healthy);
    assert_eq!(active.rate, rate);
}

async fn rotation_preserves_refresh_and_pin(f: &Fixture, keys: &Key<'_>) {
    let (scope, _) = assign(f, "remaining-refresh-rotation-pin").await;
    let checked = f.first.checkout(scope, keys).await.unwrap();
    f.first
        .save_refresh(
            checked.checked_out,
            ProtocolSecret::new(WINNER_A.to_vec()),
            keys.fixture,
            keys,
        )
        .await
        .unwrap();
    let (next_scope, _) = assign(f, "next-refresh-rotation-pin").await;
    let authority = KeyLifecycleAuthority::reauthorize(
        f.admin.administrator_id(),
        GitHubUserId::new(41001).unwrap(),
        CorrelationId::generate(),
        &BTreeSet::from([41001]),
    )
    .unwrap();
    let rotation = f
        .first
        .start_key_rotation(
            authority,
            OLD,
            NEW,
            RotationReason::ScheduledRotation,
            keys.fixture,
        )
        .await
        .unwrap();
    for _ in 0..8 {
        if !f
            .second
            .advance_key_rotation(authority, rotation, keys.fixture)
            .await
            .unwrap()
        {
            break;
        }
    }
    let covered_through = UtcTimestamp::from_offset_datetime(
        sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(&f.second.pool)
            .await
            .unwrap(),
    )
    .unwrap();
    f.first
        .retire_credential_key(
            authority,
            rotation,
            BackupEvidence {
                evidence_id: CorrelationId::generate(),
                kind: BackupEvidenceKind::SeparateRecovery,
                covered_through,
            },
            RotationReason::ScheduledRotation,
        )
        .await
        .unwrap();
    let new_key = Key {
        fixture: keys.fixture,
        write: NEW,
    };
    let next = f.second.checkout(next_scope, &new_key).await.unwrap();
    assert_eq!(next.checked_out.version, checked.checked_out.version);
    assert_eq!(next.checked_out.generation, 1);
    assert_eq!(next.material.expose(), WINNER_A);
}

async fn verified_work_survives_refresh_write_failure(f: &Fixture, keys: &Key<'_>) {
    let (scope, assessing) = assign(f, "verified-work-with-refresh-save-failure").await;
    let active = f.first.checkout(scope, keys).await.unwrap();
    let implementing = applied(
        apply_execution_fact(
            f,
            assessing,
            scope.execution,
            VerifiedExecutionFact::ReadinessCleanAndReady,
        )
        .await,
    );
    let validating = applied(
        apply_execution_fact(
            f,
            implementing,
            scope.execution,
            VerifiedExecutionFact::AgentExitAndSnapshotSealed,
        )
        .await,
    );
    // The deterministic result has already been checked. The old writer at a
    // different replica loses admission after the key cutover. The result can
    // still be committed through the normal workflow path.
    let verified = VerifiedExecutionFact::FeedbackDurable {
        sealed_summary: "Independent validation produced a useful result".into(),
        verified_draft: None,
    };
    let old_writer = Key {
        fixture: keys.fixture,
        write: OLD,
    };
    assert_eq!(
        f.second
            .save_refresh(
                active.checked_out,
                ProtocolSecret::new(WINNER_B.to_vec()),
                keys.fixture,
                &old_writer,
            )
            .await,
        Err(CredentialUseFailure::RefreshSaveFailed),
    );
    let finished = applied(apply_execution_fact(f, validating, scope.execution, verified).await);
    assert_eq!(finished.lifecycle, TaskLifecycle::AwaitingFeedback);
    let active = f
        .first
        .credential_status(ConnectionAuthority::Owner(f.owner))
        .await
        .unwrap()
        .current
        .unwrap();
    assert_eq!(active.health, ConnectionHealth::Denied);
    let mut tx = crate::context::begin_active_tenant(&f.second.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let summary: String = sqlx::query_scalar(
        "SELECT sealed_summary FROM linex.execution_results WHERE organization_id=$1 AND execution_id=$2",
    )
    .bind(scope.organization.as_uuid())
    .bind(scope.execution.as_uuid())
    .fetch_one(&mut *tx).await.unwrap();
    assert_eq!(summary, "Independent validation produced a useful result");
}

async fn repeated_refresh_conflicts_pause_new_work(f: &Fixture, keys: &Key<'_>) {
    connect(f, keys, 4, b"synthetic-conflict-test-credential").await;
    let (a, _) = assign(f, "refresh-conflicts-winner").await;
    let (b, _) = assign(f, "refresh-conflicts-first-loser").await;
    let (c, _) = assign(f, "refresh-conflicts-second-loser").await;
    let a = f.first.checkout(a, keys).await.unwrap();
    let b = f.second.checkout(b, keys).await.unwrap();
    let c = f.first.checkout(c, keys).await.unwrap();
    let save_a = || {
        f.first.save_refresh(
            a.checked_out,
            ProtocolSecret::new(WINNER_A.to_vec()),
            keys.fixture,
            keys,
        )
    };
    assert_eq!(save_a().await, Ok(RefreshDisposition::Stored));
    assert_eq!(save_a().await, Ok(RefreshDisposition::Stored));
    assert!(
        f.second
            .observe_use(
                a.checked_out,
                UsageObservation {
                    health: ConnectionHealth::Healthy,
                    successful_use: true,
                    rate: RateObservation::default(),
                }
            )
            .await
            .unwrap()
    );

    let waiting = new_task(f, "refresh-conflicts-queued-work").await;
    applied(
        observe(
            f,
            waiting,
            VerifiedTaskSignal::Scheduling(TaskScheduling::ELIGIBLE),
        )
        .await,
    );
    for credential in [b, c] {
        assert_eq!(
            f.second
                .save_refresh(
                    credential.checked_out,
                    ProtocolSecret::new(WINNER_B.to_vec()),
                    keys.fixture,
                    keys,
                )
                .await,
            Ok(RefreshDisposition::Superseded)
        );
    }
    f.first.reconcile_codex_queue().await.unwrap();
    assert_eq!(
        f.first
            .task_status(f.view, waiting.id)
            .await
            .unwrap()
            .scheduling,
        TaskScheduling::paused(PauseReason::CredentialUnhealthy, None)
    );
    let active = f
        .first
        .credential_status(ConnectionAuthority::Owner(f.owner))
        .await
        .unwrap()
        .current
        .unwrap();
    assert_eq!(active.health, ConnectionHealth::Denied);
    assert!(active.last_success_at.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires disposable PostgreSQL 18.6"]
async fn postgres_m5_3_contract() {
    let f = fixture().await;
    let project = f.grant.scope().project_id().unwrap();
    set_test_project_lifecycle(&f, project, "enabled").await;
    let envelopes = KeyFixture::default();
    let keys = Key {
        fixture: &envelopes,
        write: OLD,
    };
    pinned_checkout_competing_refresh_and_retry(&f, &keys).await;
    delayed_rate_observation_and_reset(&f, &keys).await;
    credential_test_fences_older_use(&f, &keys).await;
    rotation_preserves_refresh_and_pin(&f, &keys).await;
    verified_work_survives_refresh_write_failure(
        &f,
        &Key {
            fixture: &envelopes,
            write: NEW,
        },
    )
    .await;
    repeated_refresh_conflicts_pause_new_work(
        &f,
        &Key {
            fixture: &envelopes,
            write: NEW,
        },
    )
    .await;
    assert_context_cleared(f.first.as_ref()).await;
    assert_context_cleared(f.second.as_ref()).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL 18.6"]
async fn postgres_m5_3_upgrade_contract() {
    let f = fixture_through(Some(25)).await;
    let task = new_task(&f, "pre-refresh-migration").await;
    let seed = f.execution(task.id, task.revision);
    let execution = seed.id;
    f.first.create_execution(f.grant, seed).await.unwrap();
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let old_version = CredentialVersionId::generate();
    crate::key_lifecycle::admit_credential_write(&mut tx, OLD)
        .await
        .unwrap();
    sqlx::query("INSERT INTO linex.codex_credential_versions
        (id, organization_id, author_user_id, kind, created_at, algorithm, key_version, nonce, ciphertext)
        VALUES ($1, $2, $3, 'chatgpt', clock_timestamp(), 'AES-256-GCM', $4, $5, $6)")
        .bind(old_version.as_uuid()).bind(f.owner.organization_id().as_uuid()).bind(f.owner.user_id().as_uuid())
        .bind(OLD).bind(&[61_u8; 12][..]).bind(&[74_u8; 32][..]).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.codex_credential_heads
        (organization_id, revision, active_version_id, kind, masked_identity, plan, health, checked_at)
        VALUES ($1, 2, $2, 'chatgpt', 's•••', 'plus', 'healthy', clock_timestamp())")
        .bind(f.owner.organization_id().as_uuid()).bind(old_version.as_uuid()).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();

    let runtime = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    migrate(&runtime, &f.migration).await;
    let active = f
        .second
        .credential_status(ConnectionAuthority::Owner(f.owner))
        .await
        .unwrap();
    assert_eq!(active.revision, 2);
    let active = active.current.unwrap();
    assert_eq!(active.version, old_version);
    assert_eq!(active.rate, RateObservation::default());
    assert_eq!(active.last_success_at, None);
    let mut tx = crate::context::begin_active_tenant(&f.second.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let pinned: Option<uuid::Uuid> =
        sqlx::query_scalar("SELECT credential_version_id FROM linex.executions WHERE id=$1")
            .bind(execution.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(pinned, None);
}

#[path = "secret_use_tests.rs"]
mod secret_use;
