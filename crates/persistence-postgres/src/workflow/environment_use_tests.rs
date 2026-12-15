//! Stage delivery's Manager-side contract on real, independent PostgreSQL pools.
use super::*;
use linex_application::secrets::environment::{AdmittedEnvironment, admit_authorized_stage};

const SECONDARY: &[u8] = b"synthetic-stage-secondary-canary";
const STAGES: [(EnvironmentStage, &str); 5] = [
    (EnvironmentStage::Bootstrap, "BOOTSTRAP_VALUE"),
    (EnvironmentStage::Codex, "CODEX_VALUE"),
    (EnvironmentStage::AppStart, "APP_START_VALUE"),
    (EnvironmentStage::Validation, "VALIDATION_VALUE"),
    (EnvironmentStage::AppStop, "APP_STOP_VALUE"),
];

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires disposable PostgreSQL 18.6"]
#[allow(
    clippy::too_many_lines,
    reason = "one execution preserves its immutable stage pins through the revocation race"
)]
async fn postgres_m5_6_contract() {
    let mut f = fixture().await;
    let project = f.grant.scope().project_id().unwrap();
    set_test_project_lifecycle(&f, project, "enabled").await;
    let envelopes = KeyFixture::default();
    let keys = Key {
        fixture: &envelopes,
        write: OLD,
    };
    let (default, _) = assign(&f, "environment-default-none").await;
    let (_, _, empty) = admit_authorized_stage(
        f.first.as_ref(),
        &keys,
        default,
        EnvironmentStage::Bootstrap,
    )
    .await
    .unwrap()
    .into_parts();
    assert!(empty.is_empty());
    set_test_project_lifecycle(&f, project, "draft").await;

    let primary = create_binding(&f, &keys, CANARY, &STAGES, 51).await;
    let secondary = create_binding(
        &f,
        &keys,
        SECONDARY,
        &[(EnvironmentStage::AppStop, "STOP_AUXILIARY")],
        53,
    )
    .await;
    let current = f.first.current(f.config).await.unwrap();
    let mut requested = current.head.unwrap().requested;
    requested.secrets.extend(primary.references);
    requested.secrets.extend(secondary.references);
    let pinned = f
        .first
        .replace(
            f.config,
            ReplaceProjectSettings {
                expected_project_revision: current.project_revision,
                expected_settings_number: Some(f.number),
                requested,
            },
        )
        .await
        .unwrap();
    f.settings = pinned.id;
    f.number = pinned.number;
    set_test_project_lifecycle(&f, project, "enabled").await;
    let (scope, assessing) = assign(&f, "m56-immutable-stage-pins").await;
    let owner = ConnectionAuthority::Owner(f.owner);
    let replacement = f
        .second
        .change_secret(
            owner.clone(),
            primary.secret,
            Revision::new(1).unwrap(),
            SecretChange::Replace(value(
                &keys,
                &f,
                primary.secret,
                b"synthetic-stage-replacement-canary",
            )),
        )
        .await
        .unwrap();
    assert_ne!(replacement.current_version_id, Some(primary.version));

    let admit = |stage| admit_authorized_stage(f.first.as_ref(), &keys, scope, stage);
    for &(stage, name) in &STAGES[..3] {
        assert_primary(
            admit(stage).await.unwrap(),
            scope,
            stage,
            name,
            primary.version,
        );
    }
    assert!(matches!(
        admit(EnvironmentStage::Validation).await,
        Err(SecretUseFailure::AssignmentUnavailable)
    ));
    assert_wrong_scope(&f, &keys, scope).await;

    let implementing = applied(
        apply_execution_fact(
            &f,
            assessing,
            scope.execution,
            VerifiedExecutionFact::ReadinessCleanAndReady,
        )
        .await,
    );
    applied(
        apply_execution_fact(
            &f,
            implementing,
            scope.execution,
            VerifiedExecutionFact::AgentExitAndSnapshotSealed,
        )
        .await,
    );
    assert_primary(
        admit(EnvironmentStage::Validation).await.unwrap(),
        scope,
        EnvironmentStage::Validation,
        "VALIDATION_VALUE",
        primary.version,
    );

    let released =
        race_stage_version_revocation(&f, &keys, scope, secondary.secret, secondary.version).await;
    assert!(matches!(
        admit(EnvironmentStage::AppStop).await,
        Err(SecretUseFailure::SecretUnavailable)
    ));
    let (_, _, bindings) = released.into_parts();
    assert_eq!(bindings.len(), 2);
    assert!(
        bindings
            .iter()
            .any(|binding| binding.version() == secondary.version
                && binding.value().as_bytes() == SECONDARY)
    );
    assert!(bindings.iter().any(
        |binding| binding.version() == primary.version && binding.value().as_bytes() == CANARY
    ));
    assert_primary(
        admit(EnvironmentStage::Validation).await.unwrap(),
        scope,
        EnvironmentStage::Validation,
        "VALIDATION_VALUE",
        primary.version,
    );
    verify_admission_audit(&f, scope, primary.version, secondary.version).await;
}

struct FixtureBinding {
    secret: SecretId,
    version: linex_domain::SecretVersionId,
    references: Vec<SecretReference>,
}

async fn create_binding(
    f: &Fixture,
    keys: &Key<'_>,
    canary: &[u8],
    stages: &[(EnvironmentStage, &str)],
    seed: u8,
) -> FixtureBinding {
    let authority = ConnectionAuthority::Owner(f.owner);
    let secret = SecretId::generate();
    let created = f
        .first
        .create_secret(
            authority.clone(),
            CreateSecret {
                display_name: "Stage fixture value".into(),
                value: value(keys, f, secret, canary),
                idempotency: test_idempotency(seed),
            },
        )
        .await
        .unwrap();
    let version = created.current_version_id.unwrap();
    let grant = f
        .first
        .create_grant(
            authority,
            CreateGrant {
                project: f.grant.scope().project_id().unwrap(),
                secret,
                scope: GrantScope::AgentEnvironment {
                    stages: stages.iter().map(|(stage, _)| *stage).collect(),
                },
                idempotency: test_idempotency(seed + 1),
            },
        )
        .await
        .unwrap();
    let references = stages
        .iter()
        .map(|&(stage, name)| SecretReference {
            grant_id: grant.id,
            version_id: version,
            environment_name: Some(name.into()),
            stages: vec![stage],
        })
        .collect();
    FixtureBinding {
        secret,
        version,
        references,
    }
}

fn assert_primary(
    admitted: AdmittedEnvironment,
    expected_scope: ExecutionCredentialScope,
    expected_stage: EnvironmentStage,
    name: &str,
    version: linex_domain::SecretVersionId,
) {
    let (scope, stage, bindings) = admitted.into_parts();
    assert_eq!(scope, expected_scope);
    assert_eq!(stage, expected_stage);
    let [binding] = bindings.as_slice() else {
        panic!("expected exactly one pinned binding")
    };
    assert_eq!(binding.name(), name);
    assert_eq!(binding.version(), version);
    assert!(binding.value().as_bytes().eq(CANARY));
}

async fn assert_wrong_scope(f: &Fixture, keys: &Key<'_>, scope: ExecutionCredentialScope) {
    for stale in [
        ExecutionCredentialScope {
            organization: f.other.organization_id(),
            ..scope
        },
        ExecutionCredentialScope {
            project: ProjectId::generate(),
            ..scope
        },
        ExecutionCredentialScope {
            task: TaskId::generate(),
            ..scope
        },
        ExecutionCredentialScope {
            execution: ExecutionId::generate(),
            ..scope
        },
        ExecutionCredentialScope {
            assignment: DomainEventId::generate(),
            ..scope
        },
        ExecutionCredentialScope {
            fence: scope.fence + 1,
            ..scope
        },
    ] {
        assert!(matches!(
            admit_authorized_stage(f.second.as_ref(), keys, stale, EnvironmentStage::Bootstrap)
                .await,
            Err(SecretUseFailure::AssignmentUnavailable)
        ));
    }
}

async fn race_stage_version_revocation(
    f: &Fixture,
    keys: &Key<'_>,
    scope: ExecutionCredentialScope,
    secret: SecretId,
    version: linex_domain::SecretVersionId,
) -> AdmittedEnvironment {
    use std::time::Duration;

    let (entered, release) = crate::context::install_organization_lock_barrier(scope.organization);
    let admission =
        admit_authorized_stage(f.first.as_ref(), keys, scope, EnvironmentStage::AppStop);
    let revoke = async {
        tokio::time::timeout(Duration::from_secs(5), entered.wait())
            .await
            .unwrap();
        let write = f.second.change_secret(
            ConnectionAuthority::Owner(f.owner),
            secret,
            Revision::new(1).unwrap(),
            SecretChange::RevokeVersion(version),
        );
        tokio::pin!(write);
        let waiting = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let blocked: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity revoker
                     JOIN pg_stat_activity admission ON admission.pid=ANY(pg_blocking_pids(revoker.pid))
                     WHERE revoker.datname=current_database() AND revoker.wait_event_type='Lock'
                       AND admission.query LIKE '%FROM linex.organizations WHERE id=$1 FOR SHARE%')",
                )
                .fetch_one(&f.second.pool)
                .await
                .unwrap();
                if blocked {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        tokio::select! {
            result = &mut write => panic!("revocation completed before stage admission released its lock: {result:?}"),
            result = waiting => result.expect("revocation must wait for the admission's organization lock"),
        }
        release.wait().await;
        write.await.unwrap();
    };
    let (admitted, ()) = tokio::join!(admission, revoke);
    admitted.unwrap()
}

async fn verify_admission_audit(
    f: &Fixture,
    scope: ExecutionCredentialScope,
    primary: linex_domain::SecretVersionId,
    secondary: linex_domain::SecretVersionId,
) {
    let mut inspection = migration_connection(&f.migration).await;
    let mut tx = inspection.begin().await.unwrap();
    sqlx::query("ALTER TABLE linex.audit_events NO FORCE ROW LEVEL SECURITY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT action,after_state::text FROM linex.audit_events
         WHERE correlation_id=$1 AND after_state->>'purpose'='app_stop' ORDER BY occurred_at",
    )
    .bind(scope.correlation.as_uuid())
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    tx.rollback().await.unwrap();
    let [(admitted, released), (denied, blocked)] = rows.as_slice() else {
        panic!("one admission and one denial expected");
    };
    assert_eq!(admitted, "secret.use_admitted");
    let released: serde_json::Value = serde_json::from_str(released).unwrap();
    let blocked: serde_json::Value = serde_json::from_str(blocked).unwrap();
    assert_eq!(released["outcome"], "admitted");
    let versions = released["version_ids"].as_array().unwrap();
    assert_eq!(versions.len(), 2);
    assert!(versions.contains(&serde_json::json!(primary)));
    assert!(versions.contains(&serde_json::json!(secondary)));
    assert_eq!(denied, "secret.use_denied");
    assert_eq!(blocked["outcome"], "secret_unavailable");
    assert_eq!(blocked["version_ids"], serde_json::json!([]));
    let expected_fields = [
        "project_id",
        "execution_id",
        "assignment_id",
        "fence",
        "purpose",
        "version_ids",
        "grant_id",
        "outcome",
    ];
    for payload in [released, blocked] {
        let object = payload.as_object().unwrap();
        assert_eq!(object.len(), expected_fields.len());
        assert!(expected_fields.iter().all(|key| object.contains_key(*key)));
        assert_eq!(object["execution_id"], serde_json::json!(scope.execution));
        assert_eq!(object["assignment_id"], serde_json::json!(scope.assignment));
    }
}
