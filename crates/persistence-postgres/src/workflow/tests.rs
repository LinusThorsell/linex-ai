//! M4.1 production-port/RBAC/runtime-role qualification with two independent pools.
use super::*;
use linex_application::{AuthorizationGrant, projects::ProjectMappings};
use linex_application::{
    StartTask, ViewProjectOperationalStatus, ViewProjectSourceContent,
    project_settings::{ProjectSettingsRepository, ReplaceProjectSettings},
    workflow::*,
};
use linex_domain::{DomainEventId, ExecutionId, SettingsRevisionId, TaskId, workflow::*};
use sha2::{Digest, Sha256};
use sqlx::Row;
#[path = "adversarial_tests.rs"]
mod adversarial;
#[path = "credential_use_tests.rs"]
mod credential_use;
#[path = "delivery_tests.rs"]
mod deliveries;
#[path = "plan_tests.rs"]
mod plans;
#[path = "query_tests.rs"]
mod queries;
#[path = "reference_tests.rs"]
mod references;
#[path = "transition_tests.rs"]
mod transitions;
type WorkGrant = AuthorizationGrant<StartTask>;
struct Fixture {
    first: Arc<PostgresPersistence>,
    second: Arc<PostgresPersistence>,
    owner: OrganizationOwnerContext,
    other: OrganizationOwnerContext,
    user: AuthenticatedUserContext,
    member: AuthenticatedUserContext,
    admin: PlatformAdminContext,
    scoped_admin: PlatformAdminContext,
    config: AuthorizationGrant<ConfigureProjectSettings>,
    foreign_config: AuthorizationGrant<ConfigureProjectSettings>,
    grant: WorkGrant,
    source: AuthorizationGrant<ViewProjectSourceContent>,
    foreign: WorkGrant,
    view: AuthorizationGrant<ViewProjectOperationalStatus>,
    mappings: ProjectMappings,
    settings: SettingsRevisionId,
    number: Revision,
    migration: String,
}
impl Fixture {
    fn seed(&self, key: &str) -> TaskSeed {
        TaskSeed {
            id: TaskId::generate(),
            plane_connection: self.mappings.plane_connection_id,
            plane_discovery: self.mappings.plane_discovery_id,
            plane_workspace: self.mappings.plane_workspace.clone(),
            plane_project: self.mappings.plane_project_id.clone(),
            plane_work_item: key.into(),
            settings_revision: self.settings,
            settings_number: self.number,
        }
    }
    async fn revision(&self, task: TaskId) -> Revision {
        WorkflowRepository::task_status(self.first.as_ref(), self.view, task)
            .await
            .unwrap()
            .revision
    }
    fn execution(&self, task: TaskId, revision: Revision) -> ExecutionSeed {
        let content = "Synthetic immutable Plane title";
        ExecutionSeed {
            id: ExecutionId::generate(),
            task_id: task,
            expected_task_revision: revision,
            attempt_type: AttemptType::Readiness,
            command_id: None,
            origin: WorkflowOrigin::Plane,
            snapshot_id: DomainEventId::generate(),
            settings_revision: self.settings,
            settings_number: self.number,
            items: vec![SnapshotItem {
                kind: SnapshotItemKind::PlaneTitle,
                source_identity: "work-item/title".into(),
                source_version: Some("v1".into()),
                content_sha256: Sha256::digest(content.as_bytes()).into(),
                content: content.into(),
            }],
            retention_days: 30,
            requested_cli: "synthetic-pinned-cli".into(),
            requested_model: None,
            requested_reasoning: None,
        }
    }
    async fn write(
        &self,
        task: TaskId,
        execution: ExecutionId,
        current: ExecutionProjection,
        change: ExecutionAppend,
    ) -> ExecutionWrite {
        ExecutionWrite {
            task_id: task,
            execution_id: execution,
            expected_task_revision: self.revision(task).await,
            expected: current.into(),
            change,
            reason_code: "storage_observation".into(),
            stage: None,
            terminal: match change {
                ExecutionAppend::Terminal { outcome } => Some(TerminalRecord {
                    outcome,
                    sealed_summary: "Synthetic sealed result".into(),
                }),
                _ => None,
            },
        }
    }
    async fn append(
        &self,
        task: TaskId,
        execution: ExecutionId,
        current: ExecutionProjection,
        change: ExecutionAppend,
    ) -> ExecutionProjection {
        let write = self.write(task, execution, current, change).await;
        WorkflowRepository::append_execution(self.first.as_ref(), self.grant, write)
            .await
            .unwrap()
    }
}
#[allow(
    clippy::too_many_lines,
    reason = "one real authorization fixture shares both pools and scope roots"
)]
async fn fixture() -> Fixture {
    fixture_through(None).await
}

#[allow(
    clippy::too_many_lines,
    reason = "one fixture supplies the same scoped state across upgrade paths"
)]
async fn fixture_through(through: Option<i64>) -> Fixture {
    let runtime = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    let migration = required_test_url("LINEX_TEST_DATABASE_MIGRATION_URL");
    reset_schema(&migration).await;
    let mut baseline = migration_connection(&migration).await;
    embedded_migrator().run_to(15, &mut baseline).await.unwrap();
    drop(baseline);
    let first = setup_contract::pool(&runtime);
    let second = setup_contract::pool(&runtime);
    let mut ids = Vec::new();
    for (id, login, email) in [
        (41001, "workflow-admin", "w-admin@example.invalid"),
        (41002, "workflow-owner", "w-owner@example.invalid"),
        (41003, "workflow-other", "w-other@example.invalid"),
        (41004, "workflow-member", "w-member@example.invalid"),
    ] {
        ids.push(
            first
                .resolve_and_refresh(provider_identity(id, login, Some((email, true))))
                .await
                .unwrap(),
        );
    }
    let actor = |i: usize| {
        AuthenticatedUserContext::from_authenticated_session(
            ids[i].user_id,
            CorrelationId::generate(),
        )
    };
    let admin = authorize_platform_administrator(
        actor(0),
        &ids[0],
        &BTreeSet::from([41001]),
        PlatformScope::Global,
    )
    .unwrap();
    let alpha = OrganizationId::generate();
    let beta = OrganizationId::generate();
    for (organization_id, email, key) in [
        (alpha, "w-owner@example.invalid", 1),
        (beta, "w-other@example.invalid", 2),
    ] {
        first
            .create_organization(
                admin,
                CreateOrganizationCommand {
                    organization_id,
                    display_name: OrganizationName::new("Workflow fixture").unwrap(),
                    first_membership_id: MembershipId::generate(),
                    first_owner_email: NormalizedEmail::new(email).unwrap(),
                    idempotency: test_idempotency(key),
                },
            )
            .await
            .unwrap();
    }
    let owner = project_owner(&first, actor(1), alpha).await;
    let other = project_owner(&first, actor(2), beta).await;
    let mappings = mapping_contract::provider_rows(&migration, owner, 71).await;
    let foreign_mappings = mapping_contract::provider_rows(&migration, other, 72).await;
    let config = setup_contract::configured(&first, owner, actor(1), mappings.clone(), 3).await;
    let foreign_config =
        setup_contract::configured(&first, other, actor(2), foreign_mappings, 4).await;
    let settings = ProjectSettingsRepository::current(first.as_ref(), config)
        .await
        .unwrap()
        .head
        .unwrap();
    let project = config.scope().project_id().unwrap();
    let foreign_project = foreign_config.scope().project_id().unwrap();
    let grant = authorize_project::<StartTask>(first.as_ref(), actor(1), project)
        .await
        .unwrap();
    let foreign = authorize_project::<StartTask>(first.as_ref(), actor(2), foreign_project)
        .await
        .unwrap();
    let view = authorize_project::<ViewProjectOperationalStatus>(first.as_ref(), actor(1), project)
        .await
        .unwrap();
    deliveries::upgrade_existing(&first, &runtime, &migration, grant, &mappings, through).await;
    Fixture {
        first: Arc::clone(&first),
        second,
        owner,
        other,
        user: actor(1),
        member: actor(3),
        admin,
        scoped_admin: authorize_platform_administrator(
            actor(0),
            &ids[0],
            &BTreeSet::from([41001]),
            PlatformScope::Organization(alpha),
        )
        .unwrap(),
        config,
        foreign_config,
        grant,
        source: authorize_project::<ViewProjectSourceContent>(first.as_ref(), actor(1), project)
            .await
            .unwrap(),
        foreign,
        view,
        mappings,
        settings: settings.id,
        number: settings.number,
        migration,
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn postgres_m4_1_contract() {
    let f = fixture().await;
    identity_and_history(&f).await;
    deliveries::run(&f).await;
    adversarial::run(&f).await;
    references::run(&f).await;
    plans::run(&f).await;
    references::deletion_fence(&f).await;
    assert_context_cleared(f.first.as_ref()).await;
    assert_context_cleared(f.second.as_ref()).await;
    f.first.close().await;
    f.second.close().await;
}
#[allow(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "one fixture preserves identity across forced concurrency and immutable history checks"
)]
async fn identity_and_history(f: &Fixture) {
    let seed = f.seed("task-one");
    let (left, right) = tokio::join!(
        WorkflowRepository::create_task(f.first.as_ref(), f.grant, seed.clone()),
        WorkflowRepository::create_task(
            f.second.as_ref(),
            f.grant,
            TaskSeed {
                id: TaskId::generate(),
                ..seed.clone()
            }
        )
    );
    let task = left.unwrap();
    assert_eq!(task, right.unwrap());
    assert_eq!(task.lifecycle, TaskLifecycle::Queued);
    assert_eq!(task.scheduling.status, SchedulingStatus::Paused);
    assert_eq!(
        WorkflowRepository::task_status(f.second.as_ref(), f.view, task.id)
            .await
            .unwrap(),
        task
    );
    assert_eq!(
        WorkflowRepository::task_status(
            f.first.as_ref(),
            authorize_project::<ViewProjectOperationalStatus>(
                f.first.as_ref(),
                AuthenticatedUserContext::from_authenticated_session(
                    f.other.user_id(),
                    CorrelationId::generate()
                ),
                f.foreign.scope().project_id().unwrap()
            )
            .await
            .unwrap(),
            task.id
        )
        .await
        .unwrap_err(),
        WorkflowFailure::Access(TenancyFailure::NotFound)
    );
    let delivery = DeliveryRecord {
        id: DomainEventId::generate(),
        provider: DeliveryProvider::Plane,
        connection_id: f.mappings.plane_connection_id,
        external_id: "delivery-1".into(),
        event_kind: "workitem.updated".into(),
        api_version: Some("v2".into()),
        source_version: Some("source-v1".into()),
        body_sha256: [42; 32],
    };
    let (a, b) = tokio::join!(
        WorkflowRepository::record_delivery(f.first.as_ref(), f.grant, delivery.clone()),
        WorkflowRepository::record_delivery(
            f.second.as_ref(),
            f.grant,
            DeliveryRecord {
                id: DomainEventId::generate(),
                ..delivery.clone()
            }
        )
    );
    let delivery_id = a.unwrap();
    assert_eq!(delivery_id, b.unwrap());
    let mut conflicting = delivery.clone();
    conflicting.body_sha256 = [43; 32];
    assert_eq!(
        WorkflowRepository::record_delivery(f.first.as_ref(), f.grant, conflicting)
            .await
            .unwrap_err(),
        WorkflowFailure::Conflict
    );
    let command = CommandRecord {
        id: DomainEventId::generate(),
        task_id: task.id,
        expected_revision: task.revision,
        origin: WorkflowOrigin::Plane,
        kind: TaskCommandKind::Continue,
        source_id: "comment-1".into(),
        source_version: Some("edit-v1".into()),
        provider_actor_id: Some("actor-42".into()),
        delivery_id: Some(delivery_id),
        fingerprint: [12; 32],
        instruction: None,
        head_sha: None,
    };
    let (a, b) = tokio::join!(
        WorkflowRepository::record_command(f.first.as_ref(), f.grant, command.clone()),
        WorkflowRepository::record_command(
            f.second.as_ref(),
            f.grant,
            CommandRecord {
                id: DomainEventId::generate(),
                ..command.clone()
            }
        )
    );
    assert_eq!(a.unwrap(), b.unwrap());
    let mut changed = command.clone();
    changed.provider_actor_id = Some("different-actor".into());
    assert_eq!(
        WorkflowRepository::record_command(f.first.as_ref(), f.grant, changed)
            .await
            .unwrap_err(),
        WorkflowFailure::Conflict
    );
    let unknown_delivery = DeliveryRecord {
        id: DomainEventId::generate(),
        external_id: "unknown-delivery-1".into(),
        source_version: None,
        ..delivery.clone()
    };
    let received =
        WorkflowRepository::record_delivery(f.first.as_ref(), f.grant, unknown_delivery.clone())
            .await
            .unwrap();
    let unknown = CommandRecord {
        id: DomainEventId::generate(),
        source_id: "unversioned-comment".into(),
        source_version: None,
        delivery_id: Some(received),
        expected_revision: f.revision(task.id).await,
        ..command.clone()
    };
    let accepted = WorkflowRepository::record_command(f.first.as_ref(), f.grant, unknown.clone())
        .await
        .unwrap();
    assert_eq!(
        WorkflowRepository::record_command(
            f.second.as_ref(),
            f.grant,
            CommandRecord {
                id: DomainEventId::generate(),
                ..unknown.clone()
            }
        )
        .await
        .unwrap(),
        accepted
    );
    let mut conflict = unknown.clone();
    conflict.fingerprint = [98; 32];
    assert_eq!(
        WorkflowRepository::record_command(f.first.as_ref(), f.grant, conflict)
            .await
            .unwrap_err(),
        WorkflowFailure::Conflict
    );
    let received = WorkflowRepository::record_delivery(
        f.first.as_ref(),
        f.grant,
        DeliveryRecord {
            id: DomainEventId::generate(),
            external_id: "unknown-delivery-2".into(),
            ..unknown_delivery
        },
    )
    .await
    .unwrap();
    let next = WorkflowRepository::record_command(
        f.second.as_ref(),
        f.grant,
        CommandRecord {
            id: DomainEventId::generate(),
            delivery_id: Some(received),
            expected_revision: f.revision(task.id).await,
            ..unknown
        },
    )
    .await
    .unwrap();
    assert_ne!(next, accepted);
    let execution = f.execution(task.id, f.revision(task.id).await);
    let id = execution.id;
    let (entered, release) =
        crate::context::install_organization_lock_barrier(f.owner.organization_id());
    let p = Arc::clone(&f.first);
    let grant = f.grant;
    let seed = execution.clone();
    let writer =
        tokio::spawn(
            async move { WorkflowRepository::create_execution(p.as_ref(), grant, seed).await },
        );
    entered.wait().await;
    let p = Arc::clone(&f.second);
    let seed = ExecutionSeed {
        id: ExecutionId::generate(),
        snapshot_id: DomainEventId::generate(),
        ..execution.clone()
    };
    let mut loser =
        tokio::spawn(
            async move { WorkflowRepository::create_execution(p.as_ref(), grant, seed).await },
        );
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut loser)
            .await
            .is_err()
    );
    release.wait().await;
    let initial = writer.await.unwrap().unwrap();
    assert!(loser.await.unwrap().is_err());
    assert_eq!(
        WorkflowRepository::reconstruct_execution(f.second.as_ref(), f.source, task.id, id)
            .await
            .unwrap(),
        initial
    );
    let assigned = f
        .append(
            task.id,
            id,
            initial,
            ExecutionAppend::Epoch {
                id: DomainEventId::generate(),
                revoked: false,
            },
        )
        .await;
    for expected in [
        ExecutionExpectation {
            revision: initial.revision,
            ..assigned.into()
        },
        ExecutionExpectation {
            fence: initial.fence,
            ..assigned.into()
        },
        ExecutionExpectation {
            assignment_id: None,
            ..assigned.into()
        },
    ] {
        let mut rejected = f
            .write(
                task.id,
                id,
                assigned,
                ExecutionAppend::Phase {
                    phase: ExecutionPhase::Assessing,
                    deadline: None,
                },
            )
            .await;
        rejected.expected = expected;
        assert_eq!(
            WorkflowRepository::append_execution(f.second.as_ref(), f.grant, rejected)
                .await
                .unwrap_err(),
            WorkflowFailure::History(HistoryError::Stale)
        );
    }
    let stale = f
        .write(
            task.id,
            id,
            initial,
            ExecutionAppend::Phase {
                phase: ExecutionPhase::Assessing,
                deadline: None,
            },
        )
        .await;
    assert_eq!(
        WorkflowRepository::append_execution(f.second.as_ref(), f.grant, stale)
            .await
            .unwrap_err(),
        WorkflowFailure::History(HistoryError::Stale)
    );
    let assessing = f
        .append(
            task.id,
            id,
            assigned,
            ExecutionAppend::Phase {
                phase: ExecutionPhase::Assessing,
                deadline: None,
            },
        )
        .await;
    let mut stage = f
        .write(task.id, id, assessing, ExecutionAppend::Stage)
        .await;
    stage.stage = Some(StageRecord {
        stage: Stage::Readiness,
        disposition: StageDisposition::Observed,
        exit_code: None,
        base_sha: Some("a".repeat(40)),
        initial_sha: None,
        local_sha: None,
        pushed_sha: None,
        remote_sha: None,
        resolved_cli: Some("synthetic-pinned-cli".into()),
        resolved_model: None,
        resolved_reasoning: None,
        summary: "Read-only observation; no transition authority".into(),
    });
    let observed = WorkflowRepository::append_execution(f.first.as_ref(), f.grant, stage)
        .await
        .unwrap();
    let implementing = f
        .append(
            task.id,
            id,
            observed,
            ExecutionAppend::Phase {
                phase: ExecutionPhase::Implementing,
                deadline: None,
            },
        )
        .await;
    let replaced = f
        .append(
            task.id,
            id,
            implementing,
            ExecutionAppend::Epoch {
                id: DomainEventId::generate(),
                revoked: false,
            },
        )
        .await;
    let mut stale = f
        .write(
            task.id,
            id,
            replaced,
            ExecutionAppend::Phase {
                phase: ExecutionPhase::Validating,
                deadline: None,
            },
        )
        .await;
    stale.expected.assignment_id = assigned.assignment_id;
    assert_eq!(
        WorkflowRepository::append_execution(f.first.as_ref(), f.grant, stale)
            .await
            .unwrap_err(),
        WorkflowFailure::History(HistoryError::Stale)
    );
    let validating = f
        .append(
            task.id,
            id,
            replaced,
            ExecutionAppend::Phase {
                phase: ExecutionPhase::Validating,
                deadline: None,
            },
        )
        .await;
    let success = f
        .write(
            task.id,
            id,
            validating,
            ExecutionAppend::Terminal {
                outcome: ExecutionPhase::Succeeded,
            },
        )
        .await;
    let failure = f
        .write(
            task.id,
            id,
            validating,
            ExecutionAppend::Terminal {
                outcome: ExecutionPhase::Failed,
            },
        )
        .await;
    let (a, b) = tokio::join!(
        WorkflowRepository::append_execution(f.first.as_ref(), f.grant, success),
        WorkflowRepository::append_execution(f.second.as_ref(), f.grant, failure)
    );
    assert_ne!(a.is_ok(), b.is_ok());
    let ended = a.or(b).unwrap();
    assert_eq!(
        WorkflowRepository::reconstruct_execution(f.second.as_ref(), f.source, task.id, id)
            .await
            .unwrap(),
        ended
    );
    let late = f.write(task.id, id, ended, ExecutionAppend::Stage).await;
    let mut late = late;
    late.change = ExecutionAppend::Phase {
        phase: ExecutionPhase::Implementing,
        deadline: None,
    };
    assert_eq!(
        WorkflowRepository::append_execution(f.first.as_ref(), f.grant, late)
            .await
            .unwrap_err(),
        WorkflowFailure::History(HistoryError::Terminal)
    );
    let c = ExecutionCorrection {
        id: DomainEventId::generate(),
        task_id: task.id,
        execution_id: id,
        target: CorrectionTarget::Result,
        predecessor_id: None,
        reason: "Correct a safe factual summary".into(),
        replacement_summary: "First correction".into(),
    };
    WorkflowRepository::correct_execution(f.first.as_ref(), f.grant, c.clone())
        .await
        .unwrap();
    let second = ExecutionCorrection {
        id: DomainEventId::generate(),
        predecessor_id: Some(c.id),
        replacement_summary: "Second correction".into(),
        ..c.clone()
    };
    WorkflowRepository::correct_execution(f.second.as_ref(), f.grant, second.clone())
        .await
        .unwrap();
    assert_eq!(
        WorkflowRepository::correct_execution(
            f.first.as_ref(),
            f.grant,
            ExecutionCorrection {
                id: DomainEventId::generate(),
                ..second
            }
        )
        .await
        .unwrap_err(),
        WorkflowFailure::Conflict
    );
    assert_eq!(
        WorkflowRepository::reconstruct_execution(f.first.as_ref(), f.source, task.id, id)
            .await
            .unwrap(),
        ended
    );
    let retry = ExecutionSeed {
        attempt_type: AttemptType::Retry,
        ..f.execution(task.id, f.revision(task.id).await)
    };
    let retry_id = retry.id;
    let current = WorkflowRepository::create_execution(f.first.as_ref(), f.grant, retry)
        .await
        .unwrap();
    f.append(
        task.id,
        retry_id,
        current,
        ExecutionAppend::Terminal {
            outcome: ExecutionPhase::Feedback,
        },
    )
    .await;
    let row=sqlx::query("SELECT (SELECT count(*) FROM linex.executions WHERE task_id=$1) AS definitions,(SELECT count(*) FROM linex.execution_results WHERE task_id=$1) AS results,(SELECT count(*) FROM linex.execution_snapshot_items WHERE task_id=$1) AS items,(SELECT count(*) FROM linex.execution_corrections WHERE task_id=$1) AS corrections").bind(task.id.as_uuid());
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let counts = row.fetch_one(&mut *tx).await.unwrap();
    assert_eq!(counts.get::<i64, _>("definitions"), 2);
    assert_eq!(counts.get::<i64, _>("results"), 2);
    assert_eq!(counts.get::<i64, _>("items"), 2);
    assert_eq!(counts.get::<i64, _>("corrections"), 2);
    tx.commit().await.unwrap();
}
