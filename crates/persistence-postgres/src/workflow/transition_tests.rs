use super::*;
#[path = "transition_tests/job_tests.rs"]
mod job_tests;
#[path = "transition_tests/outbox_tests.rs"]
mod outbox_tests;
use linex_application::{
    CancelTask,
    ports::providers::{
        ExternalId, ObservationIdentity, Resource, ResourceScope, UntrustedText, WorkItem,
        WorkItemState,
    },
    workflow::transitions::{
        CommandFacts, CurrentTaskTicket, ObservationOutcome, TaskObservation, TaskRoute,
        VerifiedExecutionFact, VerifiedTaskSignal, execute_command, observe_verified_task,
    },
};
use linex_domain::workflow::task::BranchRecovery;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn postgres_m4_3_contract() {
    let f = fixture().await;
    cancellation_replay_and_rollback(&f).await;
    verified_claim_and_fenced_cancel(&f).await;
    retry_and_restart_pins(&f).await;
    merge_reauthorization_and_completion(&f).await;
    superseded_pull_request_stays_retained(&f).await;
    platform_command_is_scoped(&f).await;
    organization_suspension(&f).await;
    lifecycle_barriers(&f).await;
    assert_context_cleared(f.first.as_ref()).await;
    assert_context_cleared(f.second.as_ref()).await;
    f.first.close().await;
    f.second.close().await;
}

fn command(t: TaskStatus, kind: TaskCommandKind, source: &str) -> CommandRecord {
    CommandRecord {
        id: DomainEventId::generate(),
        task_id: t.id,
        expected_revision: t.revision,
        origin: WorkflowOrigin::Ui,
        kind,
        source_id: source.to_owned(),
        source_version: Some("v1".into()),
        provider_actor_id: None,
        delivery_id: None,
        fingerprint: [0; 32],
        instruction: None,
        head_sha: None,
    }
}

fn no_external_facts() -> CommandFacts<'static> {
    CommandFacts {
        ticket: None,
        branch: BranchRecovery::Unknown,
    }
}

async fn intent_count(f: &Fixture, id: TaskId, kind: &str) -> i64 {
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    sqlx::query_scalar(
        "SELECT count(*) FROM linex.task_transition_intents WHERE task_id=$1 AND kind=$2",
    )
    .bind(id.as_uuid())
    .bind(kind)
    .fetch_one(&mut *tx)
    .await
    .unwrap()
}

async fn status(f: &Fixture, id: TaskId) -> TaskStatus {
    f.first.task_status(f.view, id).await.unwrap()
}

#[allow(
    clippy::too_many_lines,
    reason = "tenant denial, concurrent replay and late rollback use the same seeded authority"
)]
async fn cancellation_replay_and_rollback(f: &Fixture) {
    let task = f
        .first
        .create_task(f.grant, f.seed("workflow-command-race"))
        .await
        .unwrap();
    let project = task.project_id;
    let cancel = authorize_project::<CancelTask>(f.first.as_ref(), f.user, project)
        .await
        .unwrap();
    let foreign = authorize_project::<CancelTask>(
        f.second.as_ref(),
        AuthenticatedUserContext::from_authenticated_session(
            f.other.user_id(),
            CorrelationId::generate(),
        ),
        f.foreign.scope().project_id().unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(
        execute_command(
            f.second.as_ref(),
            foreign,
            command(task, TaskCommandKind::Cancel, "foreign-cancel"),
            no_external_facts()
        )
        .await,
        Err(WorkflowFailure::Access(TenancyFailure::NotFound))
    );
    let first = command(task, TaskCommandKind::Cancel, "competing-cancel-a");
    let second = command(task, TaskCommandKind::Cancel, "competing-cancel-b");
    let (left, right) = tokio::join!(
        execute_command(f.first.as_ref(), cancel, first.clone(), no_external_facts()),
        execute_command(
            f.second.as_ref(),
            cancel,
            second.clone(),
            no_external_facts()
        )
    );
    let (receipt, winning) = match (left, right) {
        (Ok(accepted), Err(WorkflowFailure::History(HistoryError::Stale))) => (accepted, first),
        (Err(WorkflowFailure::History(HistoryError::Stale)), Ok(accepted)) => (accepted, second),
        results => panic!("expected one winner and one stale command, got {results:?}"),
    };
    assert!(!receipt.replayed);
    let replay = execute_command(
        f.second.as_ref(),
        cancel,
        CommandRecord {
            id: DomainEventId::generate(),
            ..winning.clone()
        },
        no_external_facts(),
    )
    .await
    .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.command_id, receipt.command_id);
    assert_eq!(replay.event_revision, receipt.event_revision);
    assert_eq!(status(f, task.id).await.lifecycle, TaskLifecycle::Canceled);
    assert_eq!(intent_count(f, task.id, "plane_clear_transient").await, 1);
    assert_eq!(
        execute_command(
            f.first.as_ref(),
            cancel,
            CommandRecord {
                fingerprint: [1; 32],
                ..winning
            },
            no_external_facts()
        )
        .await,
        Err(WorkflowFailure::Conflict)
    );

    let other = f
        .first
        .create_task(f.grant, f.seed("workflow-command-rollback"))
        .await
        .unwrap();
    let r = command(other, TaskCommandKind::Cancel, "cancel-audit-rollback");
    let mut migration = migration_connection(&f.migration).await;
    migration
        .execute(
            "ALTER TABLE linex.audit_events ADD CONSTRAINT reject_m43_audit CHECK
        (action<>'workflow.command_record') NOT VALID",
        )
        .await
        .unwrap();
    assert!(
        execute_command(f.first.as_ref(), cancel, r.clone(), no_external_facts())
            .await
            .is_err()
    );
    assert_eq!(status(f, other.id).await, other);
    assert_eq!(intent_count(f, other.id, "plane_clear_transient").await, 0);
    migration
        .execute("ALTER TABLE linex.audit_events DROP CONSTRAINT reject_m43_audit")
        .await
        .unwrap();
    let accepted = execute_command(f.first.as_ref(), cancel, r, no_external_facts())
        .await
        .unwrap();
    assert!(!accepted.replayed);
}

pub(super) async fn set_test_project_lifecycle(f: &Fixture, project: ProjectId, lifecycle: &str) {
    // Only the fixture stands in for the future Codex, machine and secret
    // readiness providers. Application commands still recheck durable authority.
    let mut connection = migration_connection(&f.migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.projects DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.project_provider_mappings DISABLE ROW LEVEL SECURITY").await.unwrap();
    sqlx::query("UPDATE linex.projects SET lifecycle_state=$2 WHERE id=$1")
        .bind(project.as_uuid())
        .bind(lifecycle)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE linex.project_provider_mappings SET lifecycle_state=$2 WHERE project_id=$1",
    )
    .bind(project.as_uuid())
    .bind(lifecycle)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.execute("SET CONSTRAINTS ALL IMMEDIATE; ALTER TABLE linex.projects ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.project_provider_mappings ENABLE ROW LEVEL SECURITY").await.unwrap();
    tx.commit().await.unwrap();
}

pub(super) fn work_item(f: &Fixture, key: &str, trigger: &ExternalId) -> WorkItem {
    WorkItem {
        resource: Resource {
            scope: ResourceScope {
                organization_id: f.grant.scope().organization_id(),
                connection_id: f.mappings.plane_connection_id,
                namespace: ExternalId::new(format!(
                    "{}/{}",
                    f.mappings.plane_workspace, f.mappings.plane_project_id
                ))
                .unwrap(),
            },
            id: ExternalId::new(key).unwrap(),
        },
        title: UntrustedText::new("Independent synthetic ticket").unwrap(),
        list_metadata: linex_application::workflow::queries::TicketListMetadata::default(),
        description: Some(UntrustedText::new("Synthetic description").unwrap()),
        labels: vec![trigger.clone()],
        assignees: vec![],
        state: WorkItemState::Open,
        observation: ObservationIdentity {
            delivery_id: None,
            resource_version: None,
            provider_updated_at: None,
        },
    }
}

pub(super) async fn observe(
    f: &Fixture,
    task: TaskStatus,
    signal: VerifiedTaskSignal<'_>,
) -> ObservationOutcome {
    observe_verified_task(
        f.second.as_ref(),
        CorrelationId::generate(),
        TaskObservation {
            route: TaskRoute {
                organization: f.grant.scope().organization_id(),
                project: task.project_id,
                task: task.id,
            },
            expected_revision: task.revision,
            signal,
        },
    )
    .await
    .unwrap()
}

pub(super) fn applied(outcome: ObservationOutcome) -> TaskStatus {
    let ObservationOutcome::Applied(task) = outcome else {
        panic!("expected applied transition");
    };
    task
}

#[allow(
    clippy::too_many_lines,
    reason = "one execution and fence run through the whole cancellation race"
)]
async fn verified_claim_and_fenced_cancel(f: &Fixture) {
    let key = "workflow-fenced-execution";
    let queued = f.first.create_task(f.grant, f.seed(key)).await.unwrap();
    set_test_project_lifecycle(f, queued.project_id, "enabled").await;
    let trigger = ExternalId::new("linex-trigger").unwrap();
    let item = work_item(f, key, &trigger);
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let project_revision = Revision::new(
        sqlx::query_scalar("SELECT revision FROM linex.projects WHERE id=$1")
            .bind(queued.project_id.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .unwrap(),
    )
    .unwrap();
    tx.commit().await.unwrap();
    let ticket = |task: TaskStatus| CurrentTaskTicket {
        item: &item,
        trigger_label: &trigger,
        automation_identity: None,
        project_revision,
        task_revision: task.revision,
    };
    let started = execute_command(
        f.first.as_ref(),
        f.grant,
        command(queued, TaskCommandKind::Continue, "start-synthetic-work"),
        CommandFacts {
            ticket: Some(ticket(queued)),
            branch: BranchRecovery::NoRetainedBranch,
        },
    )
    .await
    .unwrap();
    let current = status(f, queued.id).await;
    assert_eq!(current.revision, started.event_revision);
    assert_eq!(current.lifecycle, TaskLifecycle::Queued);
    let seed = f.execution(current.id, current.revision);
    let execution = seed.id;
    let provisioning = applied(
        observe(
            f,
            current,
            VerifiedTaskSignal::Claim {
                seed,
                ticket: ticket(current),
            },
        )
        .await,
    );
    assert_eq!(provisioning.lifecycle, TaskLifecycle::Provisioning);
    assert_eq!(intent_count(f, current.id, "provision_worker").await, 1);
    let pending = f
        .first
        .reconstruct_execution(f.source, current.id, execution)
        .await
        .unwrap();
    let assigned = f
        .append(
            current.id,
            execution,
            pending,
            ExecutionAppend::Epoch {
                id: DomainEventId::generate(),
                revoked: false,
            },
        )
        .await;
    let current = status(f, current.id).await;
    let assessed = applied(
        observe(
            f,
            current,
            VerifiedTaskSignal::Execution {
                binding: linex_application::workflow::transitions::BoundExecution {
                    execution,
                    expected: assigned.into(),
                },
                fact: VerifiedExecutionFact::WorkerSelfCheckAndCheckout,
            },
        )
        .await,
    );
    assert_eq!(assessed.lifecycle, TaskLifecycle::Assessing);
    let cancel = authorize_project::<CancelTask>(f.first.as_ref(), f.user, assessed.project_id)
        .await
        .unwrap();
    execute_command(
        f.first.as_ref(),
        cancel,
        command(assessed, TaskCommandKind::Cancel, "cancel-live"),
        no_external_facts(),
    )
    .await
    .unwrap();
    let current = status(f, assessed.id).await;
    assert_eq!(current.lifecycle, TaskLifecycle::Canceling);
    let late = observe(
        f,
        current,
        VerifiedTaskSignal::Execution {
            binding: linex_application::workflow::transitions::BoundExecution {
                execution,
                expected: assigned.into(),
            },
            fact: VerifiedExecutionFact::ReadinessCleanAndReady,
        },
    )
    .await;
    assert_eq!(late, ObservationOutcome::Stale);
    assert_eq!(intent_count(f, current.id, "run_implementation").await, 0);
    assert_eq!(intent_count(f, current.id, "cleanup_worker").await, 1);
    let terminal = f
        .first
        .reconstruct_execution(f.source, current.id, execution)
        .await
        .unwrap();
    assert_eq!(terminal.phase, ExecutionPhase::Canceled);
    assert!(terminal.fence > assigned.fence);
    assert_eq!(terminal.assignment_id, None);
    let cleanup_id = {
        let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
            .await
            .unwrap();
        let id: uuid::Uuid = sqlx::query_scalar(
            "SELECT id FROM linex.task_transition_intents WHERE task_id=$1 AND kind='cleanup_worker'",
        )
        .bind(current.id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        DomainEventId::from_uuid(id).unwrap()
    };
    let canceled = applied(
        observe(
            f,
            current,
            VerifiedTaskSignal::CleanupVerified { intent: cleanup_id },
        )
        .await,
    );
    assert_eq!(canceled.lifecycle, TaskLifecycle::Canceled);
    let retry = authorize_project::<linex_application::RetryTask>(
        f.first.as_ref(),
        f.user,
        canceled.project_id,
    )
    .await
    .unwrap();
    let mut revised = item.clone();
    revised.title = UntrustedText::new("Later independent title").unwrap();
    let after_edit = |task: TaskStatus| CurrentTaskTicket {
        item: &revised,
        trigger_label: &trigger,
        automation_identity: None,
        project_revision,
        task_revision: task.revision,
    };
    execute_command(
        f.first.as_ref(),
        retry,
        command(canceled, TaskCommandKind::Retry, "retry-live"),
        CommandFacts {
            ticket: Some(after_edit(canceled)),
            branch: BranchRecovery::NoRetainedBranch,
        },
    )
    .await
    .unwrap();
    let queued = status(f, canceled.id).await;
    let mut seed = f.execution(queued.id, queued.revision);
    seed.attempt_type = AttemptType::Retry;
    seed.items[0].content = revised.title.as_str().to_owned();
    seed.items[0].content_sha256 = Sha256::digest(seed.items[0].content.as_bytes()).into();
    let new_execution = seed.id;
    let _ = applied(
        observe(
            f,
            queued,
            VerifiedTaskSignal::Claim {
                seed,
                ticket: after_edit(queued),
            },
        )
        .await,
    );
    assert_ne!(new_execution, execution);
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let titles: Vec<String> = sqlx::query_scalar(
        "SELECT i.content FROM linex.executions e JOIN linex.execution_snapshot_items i
         ON (i.organization_id,i.project_id,i.task_id,i.snapshot_id)
          = (e.organization_id,e.project_id,e.task_id,e.snapshot_id)
         WHERE e.task_id=$1 ORDER BY e.attempt_number",
    )
    .bind(queued.id.as_uuid())
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        titles,
        ["Synthetic immutable Plane title", "Later independent title"]
    );
}

pub(super) async fn project_revision(f: &Fixture, project: ProjectId) -> Revision {
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    Revision::new(
        sqlx::query_scalar("SELECT revision FROM linex.projects WHERE id=$1")
            .bind(project.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .unwrap(),
    )
    .unwrap()
}

async fn preparation(f: &Fixture, task: TaskId) -> (i64, uuid::Uuid, Option<uuid::Uuid>) {
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    sqlx::query_as(
        "SELECT settings_number,branch_lineage_id,superseded_lineage_id
        FROM linex.task_transition_intents WHERE task_id=$1 AND kind='prepare_attempt'
        ORDER BY task_revision DESC LIMIT 1",
    )
    .bind(task.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap()
}

pub(super) async fn new_task(f: &Fixture, key: &str) -> TaskStatus {
    let head = ProjectSettingsRepository::current(f.first.as_ref(), f.config)
        .await
        .unwrap()
        .head
        .unwrap();
    f.first
        .create_task(
            f.grant,
            TaskSeed {
                settings_revision: head.id,
                settings_number: head.number,
                ..f.seed(key)
            },
        )
        .await
        .unwrap()
}

async fn cancel(f: &Fixture, task: TaskStatus, key: &str) -> TaskStatus {
    let authority = authorize_project::<CancelTask>(f.first.as_ref(), f.user, task.project_id)
        .await
        .unwrap();
    execute_command(
        f.first.as_ref(),
        authority,
        command(task, TaskCommandKind::Cancel, key),
        no_external_facts(),
    )
    .await
    .unwrap();
    status(f, task.id).await
}

#[allow(
    clippy::too_many_lines,
    reason = "one lineage across early cancellation, retry and restart with a new head"
)]
async fn retry_and_restart_pins(f: &Fixture) {
    use linex_application::{RestartTask, RetryTask};
    let key = "retry-and-restart";
    let queued = new_task(f, key).await;
    let trigger = ExternalId::new("verified-trigger").unwrap();
    let original = work_item(f, key, &trigger);
    let initial_project = project_revision(f, queued.project_id).await;
    let evidence = |task: TaskStatus, revision| CurrentTaskTicket {
        item: &original,
        trigger_label: &trigger,
        automation_identity: None,
        project_revision: revision,
        task_revision: task.revision,
    };
    execute_command(
        f.first.as_ref(),
        f.grant,
        command(queued, TaskCommandKind::Continue, "pin-start"),
        CommandFacts {
            ticket: Some(evidence(queued, initial_project)),
            branch: BranchRecovery::NoRetainedBranch,
        },
    )
    .await
    .unwrap();
    let initial = preparation(f, queued.id).await;
    let canceled = cancel(f, status(f, queued.id).await, "pin-cancel-initial").await;
    set_test_project_lifecycle(f, queued.project_id, "draft").await;
    let config = ProjectSettingsRepository::current(f.first.as_ref(), f.config)
        .await
        .unwrap();
    let prior = config.head.unwrap();
    let new_head = ProjectSettingsRepository::replace(
        f.first.as_ref(),
        f.config,
        ReplaceProjectSettings {
            expected_project_revision: config.project_revision,
            expected_settings_number: Some(prior.number),
            requested: prior.requested,
        },
    )
    .await
    .unwrap();
    set_test_project_lifecycle(f, queued.project_id, "enabled").await;
    let revision = project_revision(f, queued.project_id).await;
    let retry = authorize_project::<RetryTask>(f.first.as_ref(), f.user, queued.project_id)
        .await
        .unwrap();
    let restart = authorize_project::<RestartTask>(f.first.as_ref(), f.user, queued.project_id)
        .await
        .unwrap();
    execute_command(
        f.second.as_ref(),
        retry,
        command(canceled, TaskCommandKind::Retry, "pin-retry"),
        CommandFacts {
            ticket: Some(evidence(canceled, revision)),
            branch: BranchRecovery::NoRetainedBranch,
        },
    )
    .await
    .unwrap();
    assert_eq!(preparation(f, queued.id).await, initial);
    let canceled = cancel(f, status(f, queued.id).await, "pin-cancel-retry").await;
    execute_command(
        f.first.as_ref(),
        restart,
        command(canceled, TaskCommandKind::Restart, "pin-restart"),
        CommandFacts {
            ticket: Some(evidence(canceled, revision)),
            branch: BranchRecovery::Unknown,
        },
    )
    .await
    .unwrap();
    let fresh = preparation(f, queued.id).await;
    assert_eq!(fresh.0, new_head.number.get());
    assert_ne!(fresh.1, initial.1);
    assert_eq!(fresh.2, Some(initial.1));
    let task = status(f, queued.id).await;
    let mut seed = f.execution(task.id, task.revision);
    seed.attempt_type = AttemptType::Restart;
    seed.settings_number = new_head.number;
    seed.settings_revision = new_head.id;
    let execution = seed.id;
    let next = applied(
        observe(
            f,
            task,
            VerifiedTaskSignal::Claim {
                seed,
                ticket: evidence(task, revision),
            },
        )
        .await,
    );
    assert_eq!(next.lifecycle, TaskLifecycle::Provisioning);
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let pin: uuid::Uuid =
        sqlx::query_scalar("SELECT settings_revision_id FROM linex.executions WHERE id=$1")
            .bind(execution.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(pin, new_head.id.as_uuid());
}

pub(super) async fn apply_execution_fact(
    f: &Fixture,
    task: TaskStatus,
    execution: ExecutionId,
    fact: VerifiedExecutionFact,
) -> ObservationOutcome {
    let runtime = f
        .first
        .reconstruct_execution(f.source, task.id, execution)
        .await
        .unwrap();
    observe(
        f,
        task,
        VerifiedTaskSignal::Execution {
            binding: linex_application::workflow::transitions::BoundExecution {
                execution,
                expected: runtime.into(),
            },
            fact,
        },
    )
    .await
}

#[allow(
    clippy::too_many_lines,
    reason = "one verified execution through ready publication"
)]
async fn verified_review(
    f: &Fixture,
    key: &str,
) -> (
    TaskStatus,
    linex_application::workflow::transitions::PullRequestObservation,
) {
    use linex_application::workflow::transitions::{PublicationChecks, PullRequestObservation};
    let queued = new_task(f, key).await;
    let trigger = ExternalId::new("verified-trigger").unwrap();
    let item = work_item(f, key, &trigger);
    let revision = project_revision(f, queued.project_id).await;
    let ticket = |task: TaskStatus| CurrentTaskTicket {
        item: &item,
        trigger_label: &trigger,
        automation_identity: None,
        project_revision: revision,
        task_revision: task.revision,
    };
    execute_command(
        f.first.as_ref(),
        f.grant,
        command(
            queued,
            TaskCommandKind::Continue,
            &format!("review-start-{key}"),
        ),
        CommandFacts {
            ticket: Some(ticket(queued)),
            branch: BranchRecovery::NoRetainedBranch,
        },
    )
    .await
    .unwrap();
    let task = status(f, queued.id).await;
    let h = ProjectSettingsRepository::current(f.first.as_ref(), f.config)
        .await
        .unwrap()
        .head
        .unwrap();
    let mut seed = f.execution(task.id, task.revision);
    seed.settings_number = h.number;
    seed.settings_revision = h.id;
    let execution = seed.id;
    let current = applied(
        observe(
            f,
            task,
            VerifiedTaskSignal::Claim {
                seed,
                ticket: ticket(task),
            },
        )
        .await,
    );
    let pending = f
        .first
        .reconstruct_execution(f.source, current.id, execution)
        .await
        .unwrap();
    f.append(
        current.id,
        execution,
        pending,
        ExecutionAppend::Epoch {
            id: DomainEventId::generate(),
            revoked: false,
        },
    )
    .await;
    let current = status(f, current.id).await;
    let assessing = applied(
        apply_execution_fact(
            f,
            current,
            execution,
            VerifiedExecutionFact::WorkerSelfCheckAndCheckout,
        )
        .await,
    );
    let implementing = applied(
        apply_execution_fact(
            f,
            assessing,
            execution,
            VerifiedExecutionFact::ReadinessCleanAndReady,
        )
        .await,
    );
    let validating = applied(
        apply_execution_fact(
            f,
            implementing,
            execution,
            VerifiedExecutionFact::AgentExitAndSnapshotSealed,
        )
        .await,
    );
    let lineage = preparation(f, task.id).await.1;
    let pr = PullRequestObservation {
        organization: f.grant.scope().organization_id(),
        connection: f.mappings.github_connection_id,
        repository: ExternalId::new(f.mappings.github_repository_id.to_string()).unwrap(),
        lineage: DomainEventId::from_uuid(lineage).unwrap(),
        number: std::num::NonZeroU64::new(14).unwrap(),
        head: linex_application::ports::providers::CommitId::new("a".repeat(40)).unwrap(),
    };
    let false_claim = apply_execution_fact(
        f,
        validating,
        execution,
        VerifiedExecutionFact::ReadyPublication {
            expected_push: pr.head.clone(),
            checks: PublicationChecks::ValidationFailed,
            verified: pr.clone(),
        },
    )
    .await;
    assert_eq!(false_claim, ObservationOutcome::Stale);
    let review = applied(
        apply_execution_fact(
            f,
            validating,
            execution,
            VerifiedExecutionFact::ReadyPublication {
                expected_push: pr.head.clone(),
                checks: PublicationChecks::Passed,
                verified: pr.clone(),
            },
        )
        .await,
    );
    assert_eq!(review.lifecycle, TaskLifecycle::AwaitingReview);
    assert_eq!(
        f.first
            .reconstruct_execution(f.source, task.id, execution)
            .await
            .unwrap()
            .phase,
        ExecutionPhase::Succeeded
    );
    (review, pr)
}

#[allow(
    clippy::too_many_lines,
    reason = "asserts the same bound PR through authority revocation and completion"
)]
async fn merge_reauthorization_and_completion(f: &Fixture) {
    use linex_application::{
        RequestMerge,
        workflow::transitions::{MergeObservation, MergeRequirements, recheck_merge},
    };
    let (review, pr) = verified_review(f, "merge-revocation").await;
    let membership = f
        .first
        .add_membership_as_owner(
            f.owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("w-member@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(85),
            },
        )
        .await
        .unwrap()
        .membership;
    let roles = authorize_project::<ManageProjectRoleAssignments>(
        f.first.as_ref(),
        f.user,
        review.project_id,
    )
    .await
    .unwrap();
    let developer = f
        .first
        .add_project_role(
            roles,
            None,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: membership.id,
                role: ProjectRole::Developer,
                idempotency: test_idempotency(86),
            },
        )
        .await
        .unwrap()
        .assignment;
    let permission =
        authorize_project::<RequestMerge>(f.first.as_ref(), f.member, review.project_id)
            .await
            .unwrap();
    let merge_command = |task, source| CommandRecord {
        head_sha: Some(pr.head.as_str().to_owned()),
        ..command(task, TaskCommandKind::Merge, source)
    };
    let accepted = execute_command(
        f.first.as_ref(),
        permission,
        merge_command(review, "developer-merge"),
        no_external_facts(),
    )
    .await
    .unwrap();
    f.second
        .change_project_role(
            roles,
            None,
            developer.id,
            developer.revision,
            ProjectRole::Viewer,
        )
        .await
        .unwrap();
    let route = TaskRoute {
        organization: pr.organization,
        project: review.project_id,
        task: review.id,
    };
    let check = |command_id, revision| MergeObservation {
        target: linex_application::ports::providers::RefName::new("main").unwrap(),
        route,
        command_id,
        revision,
        pull_request: pr.clone(),
        requirements: MergeRequirements::Satisfied,
    };
    let denied = applied(
        recheck_merge(
            f.second.as_ref(),
            CorrelationId::generate(),
            check(accepted.command_id, accepted.event_revision),
        )
        .await
        .unwrap(),
    );
    assert_eq!(denied.lifecycle, TaskLifecycle::AwaitingReview);
    assert_eq!(intent_count(f, review.id, "merge_pull_request").await, 0);
    let owner_merge =
        authorize_project::<RequestMerge>(f.first.as_ref(), f.user, review.project_id)
            .await
            .unwrap();
    let accepted = execute_command(
        f.first.as_ref(),
        owner_merge,
        merge_command(denied, "owner-merge"),
        no_external_facts(),
    )
    .await
    .unwrap();
    let merging = applied(
        recheck_merge(
            f.second.as_ref(),
            CorrelationId::generate(),
            check(accepted.command_id, accepted.event_revision),
        )
        .await
        .unwrap(),
    );
    assert_eq!(merging.lifecycle, TaskLifecycle::Merging);
    assert_eq!(intent_count(f, review.id, "merge_pull_request").await, 1);
    assert_deferred_merge_binding(f, merging, accepted.command_id, &pr).await;
    let completed = applied(observe(f, merging, VerifiedTaskSignal::GitHubMerge(pr.clone())).await);
    assert_eq!(completed.lifecycle, TaskLifecycle::Completed);
    assert_eq!(intent_count(f, review.id, "plane_completed").await, 1);
    assert_eq!(
        observe(f, completed, VerifiedTaskSignal::GitHubMerge(pr)).await,
        ObservationOutcome::Stale
    );
}

async fn assert_deferred_merge_binding(
    f: &Fixture,
    merging: TaskStatus,
    command: DomainEventId,
    expected: &linex_application::workflow::transitions::PullRequestObservation,
) {
    use linex_application::workflow::outbox::EffectRoute;
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let (id, command_id, observation_rev, head): (uuid::Uuid, uuid::Uuid, i64, String) =
        sqlx::query_as(
            "SELECT i.id,e.command_id,g.task_revision,g.head_sha
             FROM linex.task_transition_intents i
             JOIN linex.task_events e ON (e.organization_id,e.project_id,e.task_id,e.revision)=
                                        (i.organization_id,i.project_id,i.task_id,i.task_revision)
             JOIN linex.task_git_observations g ON (g.organization_id,g.project_id,g.task_id)=
                                                  (i.organization_id,i.project_id,i.task_id)
             WHERE i.task_id=$1 AND i.task_revision=$2 AND i.kind='merge_pull_request'
               AND g.branch_lineage_id=$3 AND g.connection_id=$4 AND g.repository_id=$5
               AND g.pull_request_number=$6 AND g.task_revision<=i.task_revision
             ORDER BY g.task_revision DESC LIMIT 1",
        )
        .bind(merging.id.as_uuid())
        .bind(merging.revision.get())
        .bind(expected.lineage.as_uuid())
        .bind(expected.connection.as_uuid())
        .bind(expected.repository.as_str())
        .bind(i64::try_from(expected.number.get()).unwrap())
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(command_id, command.as_uuid());
    assert_eq!(head, expected.head.as_str());

    let route = EffectRoute {
        organization: expected.organization,
        id: linex_domain::ProviderEffectId::from_uuid(id).unwrap(),
    };
    let mut tx = crate::context::begin_provider_effect(&f.second.pool, route)
        .await
        .unwrap();
    let (disposition, recorded_revision): (String, i64) = sqlx::query_as(
        "SELECT disposition,git_observation_revision FROM linex.provider_effects
         WHERE organization_id=$1 AND id=$2",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        (disposition.as_str(), recorded_revision),
        ("deferred", observation_rev)
    );
    tx.commit().await.unwrap();
}

async fn lifecycle_barriers(f: &Fixture) {
    let project = f.config.scope().project_id().unwrap();
    let queued = new_task(f, "queued-before-project-disable").await;
    let active = new_task(f, "active-before-project-disable").await;
    let trigger = ExternalId::new("verified-trigger").unwrap();
    let item = work_item(f, "active-before-project-disable", &trigger);
    let revision = project_revision(f, project).await;
    let ticket = |task: TaskStatus| CurrentTaskTicket {
        item: &item,
        trigger_label: &trigger,
        automation_identity: None,
        project_revision: revision,
        task_revision: task.revision,
    };
    execute_command(
        f.first.as_ref(),
        f.grant,
        command(active, TaskCommandKind::Continue, "barrier-start"),
        CommandFacts {
            ticket: Some(ticket(active)),
            branch: BranchRecovery::NoRetainedBranch,
        },
    )
    .await
    .unwrap();
    let active = status(f, active.id).await;
    let head = ProjectSettingsRepository::current(f.first.as_ref(), f.config)
        .await
        .unwrap()
        .head
        .unwrap();
    let mut seed = f.execution(active.id, active.revision);
    seed.settings_number = head.number;
    seed.settings_revision = head.id;
    let id = seed.id;
    let provisioning = applied(
        observe(
            f,
            active,
            VerifiedTaskSignal::Claim {
                seed,
                ticket: ticket(active),
            },
        )
        .await,
    );

    ProjectRepository::transition(
        f.second.as_ref(),
        f.config,
        TransitionProjectCommand {
            expected: revision,
            transition: ProjectTransition::Disable,
            typed_name: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        status(f, queued.id).await.lifecycle,
        TaskLifecycle::Canceled
    );
    assert_eq!(status(f, provisioning.id).await, provisioning);
    assert_eq!(intent_count(f, provisioning.id, "cleanup_worker").await, 0);

    let get_config = ProjectRepository::configuration(f.first.as_ref(), f.config)
        .await
        .unwrap();
    ProjectRepository::delete(
        f.second.as_ref(),
        f.owner,
        project,
        TransitionProjectCommand {
            expected: get_config.project.revision,
            transition: ProjectTransition::Delete,
            typed_name: Some(get_config.project.name.as_str().to_owned()),
        },
    )
    .await
    .unwrap();
    assert!(f.first.task_status(f.view, provisioning.id).await.is_err());

    let mut c = migration_connection(&f.migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.execution_runtime DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_transition_intents DISABLE ROW LEVEL SECURITY").await.unwrap();
    let fenced: (String, i64) =
        sqlx::query_as("SELECT phase,fence FROM linex.execution_runtime WHERE execution_id=$1")
            .bind(id.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    let cleanup: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.task_transition_intents WHERE execution_id=$1 AND kind='cleanup_worker'")
        .bind(id.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(fenced, ("canceled".to_owned(), 1));
    assert_eq!(cleanup, 1);
    tx.rollback().await.unwrap();
}

async fn organization_suspension(f: &Fixture) {
    let queued = new_task(f, "queued-before-organization-suspend").await;
    let reason = AdministrativeReason::new("Synthetic workflow suspension").unwrap();
    let org = f
        .first
        .get_admin_organization(f.scoped_admin, &reason)
        .await
        .unwrap();
    let suspended = f
        .second
        .transition_organization(
            f.scoped_admin,
            &reason,
            org.revision,
            OrganizationState::Suspended,
        )
        .await
        .unwrap();
    assert!(f.first.task_status(f.view, queued.id).await.is_err());
    f.second
        .transition_organization(
            f.scoped_admin,
            &reason,
            suspended.revision,
            OrganizationState::Active,
        )
        .await
        .unwrap();
    let paused = status(f, queued.id).await;
    assert_eq!(paused.lifecycle, TaskLifecycle::Queued);
    assert_eq!(
        paused.scheduling.reason,
        Some(PauseReason::OrganizationSuspended)
    );
}

async fn platform_command_is_scoped(f: &Fixture) {
    let task = new_task(f, "scoped-platform-cancel").await;
    let grant = linex_application::authorize_project_as_admin::<CancelTask>(
        f.first.as_ref(),
        f.scoped_admin,
        task.project_id,
    )
    .await
    .unwrap();
    let command = command(task, TaskCommandKind::Cancel, "admin-cancel");
    assert_eq!(
        execute_command(
            f.second.as_ref(),
            grant,
            command.clone(),
            no_external_facts()
        )
        .await,
        Err(WorkflowFailure::Access(TenancyFailure::Forbidden))
    );
    let result = linex_application::workflow::transitions::execute_command_as_admin(
        f.second.as_ref(),
        grant,
        AdministrativeReason::new("Synthetic platform cancellation").unwrap(),
        command,
        no_external_facts(),
    )
    .await
    .unwrap();
    assert_eq!(result.event_revision, status(f, task.id).await.revision);
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let basis: String =
        sqlx::query_scalar("SELECT authorization_basis FROM linex.task_commands WHERE id=$1")
            .bind(result.command_id.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(basis, "platform_admin");
}

async fn superseded_pull_request_stays_retained(f: &Fixture) {
    use linex_application::{RestartTask, RetryTask};
    let key = "superseded-pull-request";
    let (review, pr) = verified_review(f, key).await;
    let canceled = cancel(f, review, "cancel-with-pr").await;
    let revision = project_revision(f, review.project_id).await;
    let trigger = ExternalId::new("verified-trigger").unwrap();
    let item = work_item(f, key, &trigger);
    let ticket = |task: TaskStatus| CurrentTaskTicket {
        item: &item,
        trigger_label: &trigger,
        automation_identity: None,
        project_revision: revision,
        task_revision: task.revision,
    };
    let retry = authorize_project::<RetryTask>(f.first.as_ref(), f.user, review.project_id)
        .await
        .unwrap();
    let retry_request = command(canceled, TaskCommandKind::Retry, "retry-with-pr");
    assert_eq!(
        execute_command(
            f.first.as_ref(),
            retry,
            retry_request.clone(),
            CommandFacts {
                ticket: Some(ticket(canceled)),
                branch: BranchRecovery::MissingOrDiverged
            },
        )
        .await,
        Err(WorkflowFailure::RestartRequired),
    );
    execute_command(
        f.first.as_ref(),
        retry,
        retry_request,
        CommandFacts {
            ticket: Some(ticket(canceled)),
            branch: BranchRecovery::VerifiedIntact,
        },
    )
    .await
    .unwrap();
    assert_eq!(preparation(f, review.id).await.1, pr.lineage.as_uuid());
    let canceled_again = cancel(f, status(f, review.id).await, "cancel-after-retry-with-pr").await;
    let restart = authorize_project::<RestartTask>(f.first.as_ref(), f.user, review.project_id)
        .await
        .unwrap();
    execute_command(
        f.first.as_ref(),
        restart,
        command(canceled_again, TaskCommandKind::Restart, "restart-with-pr"),
        CommandFacts {
            ticket: Some(ticket(canceled_again)),
            branch: BranchRecovery::Unknown,
        },
    )
    .await
    .unwrap();
    let next = status(f, review.id).await;
    assert_eq!(
        preparation(f, review.id).await.2,
        Some(pr.lineage.as_uuid())
    );
    assert_eq!(
        observe(f, next, VerifiedTaskSignal::GitHubMerge(pr.clone())).await,
        ObservationOutcome::Stale
    );
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let retained: (i64, String) = sqlx::query_as(
        "SELECT pull_request_number, head_sha FROM linex.task_git_observations WHERE task_id=$1 AND branch_lineage_id=$2",
    )
    .bind(review.id.as_uuid()).bind(pr.lineage.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(
        retained,
        (
            i64::try_from(pr.number.get()).unwrap(),
            pr.head.as_str().to_owned()
        )
    );
}

pub(super) async fn qualify_browser_merge(f: &Fixture) {
    use linex_application::{
        RequestMerge,
        workflow::{
            operations::{BrowserTaskOperations, CommandProgress, TaskOperationQueries},
            queries::TaskQueries,
        },
    };

    let project = f.grant.scope().project_id().unwrap();
    set_test_project_lifecycle(f, project, "enabled").await;
    seed_browser_setup_binding(f, project).await;
    let (review, pr) = verified_review(f, "browser-merge").await;
    let grant = authorize_project::<RequestMerge>(f.first.as_ref(), f.user, project)
        .await
        .unwrap();
    let details = f
        .second
        .developer_task(f.source, review.id)
        .await
        .unwrap()
        .task;
    assert!(details.allowed_actions.contains(&TaskCommandKind::Merge));
    assert_eq!(details.merge_head.as_deref(), Some(pr.head.as_str()));
    let wrong = CommandRecord {
        head_sha: Some("0".repeat(40)),
        ..command(review, TaskCommandKind::Merge, "browser-merge-mismatch")
    };
    assert_eq!(
        f.second
            .execute_browser_command(
                grant,
                wrong,
                TaskLifecycle::AwaitingReview,
                no_external_facts()
            )
            .await,
        Err(WorkflowFailure::Conflict),
    );
    assert_eq!(status(f, review.id).await, review);
    let bound = CommandRecord {
        head_sha: Some(pr.head.as_str().to_owned()),
        ..command(review, TaskCommandKind::Merge, "browser-merge-bound")
    };
    let accepted = f
        .first
        .execute_browser_command(
            grant,
            bound,
            TaskLifecycle::AwaitingReview,
            no_external_facts(),
        )
        .await
        .unwrap();
    let operation = f
        .second
        .task_operation(f.source, review.id, accepted.command_id)
        .await
        .unwrap();
    assert_eq!(operation.progress, CommandProgress::Pending);
    assert_eq!(
        status(f, review.id).await.lifecycle,
        TaskLifecycle::MergeQueued
    );
    assert_eq!(intent_count(f, review.id, "verify_merge").await, 1);
    assert_eq!(intent_count(f, review.id, "merge_pull_request").await, 0);
}

pub(super) async fn qualify_browser_commands_over_http(f: &Fixture) {
    let Some(reader) = std::env::var_os("LINEX_TEST_TASK_HTTP_CONTRACT") else {
        return;
    };
    let recovery_item = "http-recovery";
    let recovery = new_task(f, recovery_item).await;
    let blocked = new_task(f, "http-expired-proof").await;
    let stale_setup = new_task(f, "http-expired-setup").await;
    let superseded_setup = new_task(f, "http-superseded-setup").await;
    let (steer, _) = verified_review(f, "http-steer").await;
    let (merge, retained_pr) = verified_review(f, "http-merge").await;
    seed_browser_eligibility(
        f,
        recovery.project_id,
        &[
            recovery.id,
            steer.id,
            merge.id,
            blocked.id,
            stale_setup.id,
            superseded_setup.id,
        ],
        [blocked.id, stale_setup.id, superseded_setup.id],
    )
    .await;

    let original_writes = reject_browser_commands_over_http(f, &reader, recovery).await;
    run_browser_http_child(
        f,
        &reader,
        "task_commands_http_child",
        &[
            ("LINEX_TEST_TASK_HTTP_RECOVERY", recovery.id.to_string()),
            ("LINEX_TEST_TASK_HTTP_STEER", steer.id.to_string()),
            ("LINEX_TEST_TASK_HTTP_MERGE", merge.id.to_string()),
            ("LINEX_TEST_TASK_HTTP_BLOCKED", blocked.id.to_string()),
            (
                "LINEX_TEST_TASK_HTTP_EXPIRED_SETUP",
                stale_setup.id.to_string(),
            ),
            (
                "LINEX_TEST_TASK_HTTP_SUPERSEDED_SETUP",
                superseded_setup.id.to_string(),
            ),
        ],
    )
    .await;
    let committed_writes = browser_command_write_set(f, recovery).await;
    for field in [
        "commands",
        "events",
        "intents",
        "jobs",
        "job_dispatch",
        "effects",
        "effect_dispatch",
    ] {
        assert!(
            committed_writes[field].as_i64().unwrap() > original_writes[field].as_i64().unwrap(),
            "the successful browser commands must commit {field}"
        );
    }
    let routes = verify_browser_recovery(f, recovery.id).await;
    let [superseded, failed, applied] =
        job_tests::settle_browser_operations(f, recovery, recovery_item, routes).await;
    run_browser_http_child(
        f,
        &reader,
        "settled_task_operations_http_child",
        &[
            ("LINEX_TEST_TASK_HTTP_RECOVERY", recovery.id.to_string()),
            ("LINEX_TEST_TASK_HTTP_SUPERSEDED", superseded.to_string()),
            ("LINEX_TEST_TASK_HTTP_FAILED", failed.to_string()),
            ("LINEX_TEST_TASK_HTTP_APPLIED", applied.to_string()),
        ],
    )
    .await;
    assert_eq!(
        status(f, steer.id).await.lifecycle,
        TaskLifecycle::RevisionQueued
    );
    assert_eq!(intent_count(f, steer.id, "prepare_attempt").await, 2);
    assert_eq!(
        status(f, merge.id).await.lifecycle,
        TaskLifecycle::RevisionQueued
    );
    assert_eq!(intent_count(f, merge.id, "verify_merge").await, 1);
    assert_eq!(intent_count(f, merge.id, "merge_pull_request").await, 0);
    let (_, branch, superseded) = preparation(f, merge.id).await;
    assert_ne!(branch, retained_pr.lineage.as_uuid());
    assert_eq!(superseded, Some(retained_pr.lineage.as_uuid()));
    for denied in [blocked, stale_setup, superseded_setup] {
        assert_eq!(status(f, denied.id).await, denied);
        assert_eq!(intent_count(f, denied.id, "prepare_attempt").await, 0);
    }
    println!("M4.6 task-command HTTP contract passed");
}

pub(super) async fn qualify_browser_retry_evidence(f: &Fixture) {
    use linex_application::{
        RetryTask,
        workflow::operations::{BrowserTaskOperations, CommandProgress, TaskOperationQueries},
    };

    let key = "browser-retry-evidence";
    let (review, pr) = verified_review(f, key).await;
    let canceled = cancel(f, review, "cancel-retained-browser-retry").await;
    let (settings, lineage, _) = preparation(f, review.id).await;
    let prior_preparations = intent_count(f, review.id, "prepare_attempt").await;
    assert_eq!(lineage, pr.lineage.as_uuid());
    let grant = authorize_project::<RetryTask>(f.second.as_ref(), f.user, review.project_id)
        .await
        .unwrap();
    let request = command(
        canceled,
        TaskCommandKind::Retry,
        "retry-with-trusted-ancestry",
    );
    assert_browser_retry_requires_persisted_ticket(f, canceled, grant, &request, key).await;

    super::queries::seed_current_ticket_proof(f, canceled).await;
    for (branch, expected) in [
        (
            BranchRecovery::Unknown,
            WorkflowFailure::PrerequisiteUnavailable,
        ),
        (
            BranchRecovery::NoRetainedBranch,
            WorkflowFailure::PrerequisiteUnavailable,
        ),
        (
            BranchRecovery::MissingOrDiverged,
            WorkflowFailure::RestartRequired,
        ),
    ] {
        assert_eq!(
            f.second
                .execute_browser_command(
                    grant,
                    request.clone(),
                    TaskLifecycle::Canceled,
                    CommandFacts {
                        ticket: None,
                        branch
                    }
                )
                .await,
            Err(expected)
        );
    }
    assert_eq!(status(f, review.id).await, canceled);
    assert_eq!(
        intent_count(f, review.id, "prepare_attempt").await,
        prior_preparations
    );
    let accepted = f
        .second
        .execute_browser_command(
            grant,
            request.clone(),
            TaskLifecycle::Canceled,
            CommandFacts {
                ticket: None,
                branch: BranchRecovery::VerifiedIntact,
            },
        )
        .await
        .unwrap();
    assert!(!accepted.replayed);
    let replay = f
        .first
        .execute_browser_command(grant, request, TaskLifecycle::Canceled, no_external_facts())
        .await
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.command_id, accepted.command_id);
    assert_eq!(replay.event_revision, accepted.event_revision);
    assert_eq!(preparation(f, review.id).await, (settings, lineage, None));
    let operation = f
        .first
        .task_operation(f.source, review.id, accepted.command_id)
        .await
        .unwrap();
    assert_eq!(operation.progress, CommandProgress::Pending);
    assert_eq!(
        intent_count(f, review.id, "prepare_attempt").await,
        prior_preparations + 1
    );
}

async fn assert_browser_retry_requires_persisted_ticket(
    f: &Fixture,
    task: TaskStatus,
    grant: AuthorizationGrant<linex_application::RetryTask>,
    request: &CommandRecord,
    item_key: &str,
) {
    use linex_application::workflow::operations::BrowserTaskOperations;

    let trigger = ExternalId::new("verified-trigger").unwrap();
    let item = work_item(f, item_key, &trigger);
    let revision = project_revision(f, task.project_id).await;
    assert_eq!(
        f.second
            .execute_browser_command(
                grant,
                request.clone(),
                TaskLifecycle::Canceled,
                CommandFacts {
                    ticket: Some(CurrentTaskTicket {
                        item: &item,
                        trigger_label: &trigger,
                        automation_identity: None,
                        project_revision: revision,
                        task_revision: task.revision,
                    }),
                    branch: BranchRecovery::VerifiedIntact,
                }
            )
            .await,
        Err(WorkflowFailure::PrerequisiteUnavailable)
    );
}

async fn reject_browser_commands_over_http(
    f: &Fixture,
    reader: &std::ffi::OsStr,
    task: TaskStatus,
) -> serde_json::Value {
    let before = browser_command_write_set(f, task).await;
    assert_eq!(before["revision"], task.revision.get());
    let mut migration = migration_connection(&f.migration).await;
    sqlx::query(
        "ALTER TABLE linex.audit_events ADD CONSTRAINT fixture_reject_http_command_audit
         CHECK (action <> 'workflow.command_record') NOT VALID",
    )
    .execute(&mut migration)
    .await
    .unwrap();
    run_browser_http_child(
        f,
        reader,
        "task_command_rollback_http_child",
        &[("LINEX_TEST_TASK_HTTP_RECOVERY", task.id.to_string())],
    )
    .await;
    sqlx::query("ALTER TABLE linex.audit_events DROP CONSTRAINT fixture_reject_http_command_audit")
        .execute(&mut migration)
        .await
        .unwrap();
    assert_eq!(browser_command_write_set(f, task).await, before);
    before
}

async fn browser_command_write_set(f: &Fixture, task: TaskStatus) -> serde_json::Value {
    use sqlx::{Connection as _, Executor as _};

    let mut reader = migration_connection(&f.migration).await;
    let mut tx = reader.begin().await.unwrap();
    // Inspect every task write, including the job and outbox rows normally
    // hidden from a browser transaction. Roll back the fixture's DDL.
    tx.execute(
        "ALTER TABLE linex.tasks NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_commands NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_events NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_transition_intents NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_jobs NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_job_dispatch NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.provider_effects NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.provider_effect_dispatch NO FORCE ROW LEVEL SECURITY",
    )
    .await
    .unwrap();
    let writes: String = sqlx::query_scalar(
        "WITH jobs AS (
             SELECT id,organization_id FROM linex.task_jobs WHERE organization_id=$1 AND project_id=$2 AND task_id=$3
         ), effects AS (
             SELECT id,organization_id FROM linex.provider_effects WHERE organization_id=$1 AND project_id=$2 AND task_id=$3
         )
         SELECT jsonb_build_object(
             'revision', (SELECT revision FROM linex.tasks WHERE organization_id=$1 AND project_id=$2 AND id=$3),
             'commands', (SELECT count(*) FROM linex.task_commands WHERE organization_id=$1 AND project_id=$2 AND task_id=$3),
             'events', (SELECT count(*) FROM linex.task_events WHERE organization_id=$1 AND project_id=$2 AND task_id=$3),
             'intents', (SELECT count(*) FROM linex.task_transition_intents WHERE organization_id=$1 AND project_id=$2 AND task_id=$3),
             'jobs', (SELECT count(*) FROM jobs),
             'job_dispatch', (SELECT count(*) FROM linex.task_job_dispatch d JOIN jobs j ON (d.organization_id,d.job_id)=(j.organization_id,j.id)),
             'effects', (SELECT count(*) FROM effects),
             'effect_dispatch', (SELECT count(*) FROM linex.provider_effect_dispatch d JOIN effects e ON (d.organization_id,d.effect_id)=(e.organization_id,e.id))
         )::text",
    )
    .bind(f.owner.organization_id().as_uuid())
    .bind(task.project_id.as_uuid())
    .bind(task.id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.rollback().await.unwrap();
    serde_json::from_str(&writes).unwrap()
}

pub(super) async fn run_browser_http_child(
    f: &Fixture,
    reader: &std::ffi::OsStr,
    test: &str,
    inputs: &[(&str, String)],
) {
    let mut command = std::process::Command::new(reader);
    command
        .args([
            "--ignored",
            "--exact",
            &format!("task_read_vertical::{test}"),
        ])
        .env(
            "LINEX_TEST_TASK_HTTP_ORG",
            f.owner.organization_id().to_string(),
        )
        .env("LINEX_TEST_TASK_HTTP_ACTOR", f.user.user_id().to_string())
        .envs(inputs.iter().map(|(key, value)| (key, value)));
    let result = tokio::task::spawn_blocking(move || command.output())
        .await
        .unwrap()
        .unwrap();
    let output = String::from_utf8_lossy(&result.stdout);
    assert!(result.status.success(), "{test} failed: {output}");
    assert!(output.contains("test result: ok. 1 passed;"));
}

async fn seed_browser_eligibility(
    f: &Fixture,
    project: ProjectId,
    tasks: &[TaskId],
    [expired_ticket, expired_setup, superseded_setup]: [TaskId; 3],
) {
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    sqlx::query(
        "UPDATE linex.tasks t SET work_item_eligibility='eligible',
          work_item_eligibility_revision=p.revision,work_item_eligibility_at=statement_timestamp()-
              CASE WHEN t.id=$4 THEN interval '3 minutes' ELSE interval '0' END,
          work_item_eligibility_setup_at=statement_timestamp()-
              CASE WHEN t.id=$5 THEN interval '6 minutes' ELSE interval '3 minutes' END,
          work_item_eligibility_setup_number=CASE WHEN t.id=$6 THEN 1 ELSE p.latest_setup_number END
         FROM linex.projects p WHERE (t.organization_id,t.project_id)=(p.organization_id,p.id)
           AND t.organization_id=$1 AND t.project_id=$2 AND t.id=ANY($3)",
    )
    .bind(f.owner.organization_id().as_uuid())
    .bind(project.as_uuid())
    .bind(tasks.iter().map(|task| task.as_uuid()).collect::<Vec<_>>())
    .bind(expired_ticket.as_uuid())
    .bind(expired_setup.as_uuid())
    .bind(superseded_setup.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

async fn seed_browser_setup_binding(f: &Fixture, project: ProjectId) {
    use sqlx::{Connection as _, Executor as _};

    let mut migration = migration_connection(&f.migration).await;
    let mut tx = migration.begin().await.unwrap();
    // Browser command fixtures supply a checked setup independently of the
    // setup adapter. The M3.6 and Git removal cases exercise setup admission.
    tx.execute(
        "ALTER TABLE linex.projects NO FORCE ROW LEVEL SECURITY;
                ALTER TABLE linex.project_task_git_bindings NO FORCE ROW LEVEL SECURITY",
    )
    .await
    .unwrap();
    sqlx::query(
        "UPDATE linex.projects SET latest_setup_number=2 WHERE organization_id=$1 AND id=$2",
    )
    .bind(f.owner.organization_id().as_uuid())
    .bind(project.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO linex.project_task_git_bindings
         (organization_id,project_id,setup_number,github_connection_id,github_repository_id,
          github_connection_revision,invalidated) VALUES ($1,$2,2,$3,$4,1,false)",
    )
    .bind(f.owner.organization_id().as_uuid())
    .bind(project.as_uuid())
    .bind(f.mappings.github_connection_id.as_uuid())
    .bind(f.mappings.github_repository_id)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.execute(
        "ALTER TABLE linex.project_task_git_bindings FORCE ROW LEVEL SECURITY;
                ALTER TABLE linex.projects FORCE ROW LEVEL SECURITY",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

async fn verify_browser_recovery(f: &Fixture, task: TaskId) -> [uuid::Uuid; 3] {
    assert_eq!(
        status(f, task).await.lifecycle,
        TaskLifecycle::RevisionQueued
    );
    let mut tx = crate::context::begin_active_tenant(&f.second.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let rows: Vec<(String, i64, uuid::Uuid, Option<uuid::Uuid>, uuid::Uuid)> = sqlx::query_as(
        "SELECT attempt_type,settings_number,branch_lineage_id,superseded_lineage_id,id
         FROM linex.task_transition_intents
         WHERE organization_id=$1 AND task_id=$2 AND kind='prepare_attempt' ORDER BY task_revision",
    )
    .bind(f.owner.organization_id().as_uuid())
    .bind(task.as_uuid())
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    let [readiness, retry, restart] = rows.as_slice() else {
        panic!("expected exactly three preparation jobs");
    };
    assert_eq!(
        (&readiness.0[..], &retry.0[..], &restart.0[..]),
        ("readiness", "retry", "restart")
    );
    assert_eq!(readiness.1, retry.1);
    assert_eq!(readiness.2, retry.2);
    assert_ne!(readiness.2, restart.2);
    assert_eq!(restart.3, Some(readiness.2));
    tx.commit().await.unwrap();
    for row in &rows {
        use linex_application::workflow::jobs::JobRoute;
        let route = JobRoute {
            organization: f.owner.organization_id(),
            id: DomainEventId::from_uuid(row.4).unwrap(),
        };
        let mut job = job_tests::exact_context(f.second.as_ref(), route).await;
        let target: uuid::Uuid = sqlx::query_scalar(
            "SELECT task_id FROM linex.task_jobs WHERE organization_id=$1 AND id=$2 AND kind='prepare_attempt'",
        ).bind(route.organization.as_uuid()).bind(route.id.as_uuid()).fetch_one(&mut *job).await.unwrap();
        assert_eq!(target, task.as_uuid());
        job.commit().await.unwrap();
    }
    assert_eq!(intent_count(f, task, "plane_clear_transient").await, 2);
    assert_eq!(
        intent_count(f, task, "plane_clear_recovery_labels").await,
        2
    );
    [readiness.4, retry.4, restart.4]
}
