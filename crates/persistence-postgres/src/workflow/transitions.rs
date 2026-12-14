//! Authoritative task transitions and their durable effects.
pub(super) mod claims;
mod commands;
pub(super) use commands::available_actions;
pub(super) mod git;
mod lifecycle;
pub(super) mod observations;
mod plane_refresh;

pub(crate) use lifecycle::{consume_project_barrier, observe_plane, suspend_organization};

use linex_application::workflow::{
    ExecutionSeed, ExecutionWrite, TaskStatus, TerminalRecord, WorkflowFailure,
    transitions::PullRequestObservation,
};
use linex_domain::{
    DomainEventId, ExecutionId, UtcTimestamp,
    workflow::{
        AttemptType, ExecutionAppend, ExecutionProjection, HistoryError, WorkflowOrigin,
        task::{
            BranchRecovery, ExecutionChange, TaskFacts, TaskInput, TaskIntent, TaskRejection,
            TaskTransition,
        },
    },
};
use sqlx::{Row, postgres::PgRow};

use super::{
    Scope, Tx, append_task_transition, db,
    execution::{append_execution_fact, insert_execution, runtime_integrity},
    internal,
    jobs::enqueue,
    now,
};
use git::load_pull_request;

struct LockedTask {
    status: TaskStatus,
    execution: Option<(ExecutionId, ExecutionProjection)>,
    execution_history_matches: bool,
    requested_attempt: AttemptType,
    attempt_started: bool,
    readiness_settled: bool,
    prepared: Option<PreparedAttempt>,
    pull_request: Option<PullRequestObservation>,
}

impl LockedTask {
    fn decide(&self, facts: TaskFacts, input: TaskInput) -> Result<TaskTransition, TaskRejection> {
        if !self.execution_history_matches
            && self.status.lifecycle == linex_domain::workflow::TaskLifecycle::Failed
        {
            return Err(if matches!(input, TaskInput::Command(_)) {
                TaskRejection::Conflict
            } else {
                TaskRejection::NoOp
            });
        }
        let input = if self.execution_history_matches {
            input
        } else {
            TaskInput::InvariantViolation
        };
        facts.decide(input)
    }
    fn facts(&self) -> TaskFacts {
        TaskFacts {
            lifecycle: self.status.lifecycle,
            scheduling: self.status.scheduling,
            execution: self.execution.map(|(_, runtime)| runtime.phase),
            attempt_started: self.attempt_started,
            has_pull_request: self.pull_request.is_some(),
            prerequisites_current: false,
            start_eligibility_current: false,
            recovery: BranchRecovery::Unknown,
            requested_attempt: self.requested_attempt,
            automatic_retries: 0,
            readiness_settled: self.readiness_settled,
        }
    }
}

async fn locked_facts(
    tx: &mut Tx<'_>,
    s: Scope,
    status: TaskStatus,
) -> Result<LockedTask, WorkflowFailure> {
    let last = sqlx::query(
        "SELECT e.id, e.attempt_type, r.ended_at
         FROM linex.executions e JOIN linex.execution_runtime r
           ON (r.organization_id,r.project_id,r.task_id,r.execution_id)=(e.organization_id,e.project_id,e.task_id,e.id)
         WHERE e.organization_id=$1 AND e.project_id=$2 AND e.task_id=$3
         ORDER BY e.attempt_number DESC LIMIT 1",
    )
    .bind(s.org.as_uuid())
    .bind(s.project.as_uuid())
    .bind(status.id.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;

    let mut execution_history_matches = true;
    let (execution, requested_attempt) = if let Some(row) = &last {
        let id = ExecutionId::from_uuid(row.try_get("id").map_err(internal)?).map_err(internal)?;
        let execution = if row
            .try_get::<Option<time::OffsetDateTime>, _>("ended_at")
            .map_err(internal)?
            .is_none()
        {
            let (projection, matches) = runtime_integrity(tx, s, status.id, id).await?;
            execution_history_matches = matches;
            Some((id, projection))
        } else {
            None
        };
        (
            execution,
            AttemptType::parse(row.try_get("attempt_type").map_err(internal)?)?,
        )
    } else {
        (None, AttemptType::Readiness)
    };
    let prepared = load_prepared_attempt(tx, s, status).await?;
    let pull_request = load_pull_request(tx, s, status, prepared.as_ref()).await?;
    let readiness_settled = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM linex.task_events WHERE organization_id=$1 AND project_id=$2 AND task_id=$3
         AND (reason_code='readiness_verified' OR (prior_state='assessing' AND reason_code='feedback_required'))
         AND revision>COALESCE((SELECT MAX(revision) FROM linex.task_events WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND reason_code='restart_requested'),0))",
    ).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(status.id.as_uuid()).fetch_one(&mut **tx).await.map_err(db)?;
    Ok(LockedTask {
        status,
        execution,
        execution_history_matches,
        requested_attempt,
        attempt_started: last.is_some(),
        readiness_settled,
        prepared,
        pull_request,
    })
}

#[derive(Clone, Copy)]
struct Attribution<'a> {
    origin: WorkflowOrigin,
    command: Option<DomainEventId>,
    delivery: Option<DomainEventId>,
    admin_reason: Option<&'a str>,
    terminal_summary: Option<&'a str>,
}

#[allow(
    clippy::too_many_lines,
    reason = "keep projection, fencing, audit and effect writes together in commit order"
)]
async fn commit_transition(
    tx: &mut Tx<'_>,
    s: Scope,
    row: &PgRow,
    locked: &LockedTask,
    transition: TaskTransition,
    attribution: Attribution<'_>,
    seed: Option<ExecutionSeed>,
) -> Result<TaskStatus, WorkflowFailure> {
    let at = now(tx).await?;
    let current = locked.status;
    let reason = transition.reason.as_str();
    let (next, event) = append_task_transition(
        tx,
        s,
        current,
        transition.lifecycle,
        transition.scheduling,
        attribution.origin,
        reason,
        at,
        attribution.command,
        attribution.delivery,
    )
    .await?;
    let mut execution_id = locked.execution.map(|(id, _)| id);
    let execution = match transition.execution {
        ExecutionChange::Keep => None,
        ExecutionChange::Phase(phase) => Some((
            ExecutionAppend::Phase {
                phase,
                deadline: None,
            },
            None,
        )),
        // Preserve a corrupt immutable history for investigation. The task
        // revision still fences every subsequent effect and cleanup is durable.
        ExecutionChange::Finish(_) if !locked.execution_history_matches => None,
        ExecutionChange::Finish(outcome) => Some((
            ExecutionAppend::Terminal { outcome },
            Some(TerminalRecord {
                outcome,
                sealed_summary: attribution.terminal_summary.unwrap_or_default().to_owned(),
            }),
        )),
        ExecutionChange::Create(kind) => {
            let seed = seed.ok_or(HistoryError::InvalidInput)?;
            if seed.attempt_type != kind {
                return Err(HistoryError::InvalidInput.into());
            }
            execution_id = Some(seed.id);
            insert_execution(tx, s, seed, at).await?;
            if locked.prepared.is_none() {
                append_intent(
                    tx,
                    s,
                    row,
                    next,
                    execution_id,
                    TaskIntent::PrepareAttempt(kind, None),
                    at,
                )
                .await?;
            }
            None
        }
    };
    if let Some((change, terminal)) = execution {
        let (id, mut projection) = locked.execution.ok_or(HistoryError::Inconsistent)?;
        if terminal.is_some() && projection.assignment_id.is_some() {
            projection = append_execution_fact(
                tx,
                s,
                ExecutionWrite {
                    task_id: current.id,
                    execution_id: id,
                    expected_task_revision: current.revision,
                    expected: projection.into(),
                    change: ExecutionAppend::Epoch {
                        id: DomainEventId::generate(),
                        revoked: true,
                    },
                    reason_code: "assignment_revoked".into(),
                    stage: None,
                    terminal: None,
                },
                attribution.origin,
                at,
            )
            .await?;
        }
        append_execution_fact(
            tx,
            s,
            ExecutionWrite {
                task_id: current.id,
                execution_id: id,
                expected_task_revision: current.revision,
                expected: projection.into(),
                change,
                reason_code: reason.to_owned(),
                stage: None,
                terminal,
            },
            attribution.origin,
            at,
        )
        .await?;
    }
    for intent in transition.intents {
        append_intent(tx, s, row, next, execution_id, intent, at).await?;
    }
    if next.scheduling == linex_domain::workflow::TaskScheduling::ELIGIBLE
        && matches!(
            current.scheduling.reason,
            Some(
                linex_domain::workflow::PauseReason::CredentialRateLimited
                    | linex_domain::workflow::PauseReason::CredentialUnhealthy
            )
        )
        && let Some(prepared) = &locked.prepared
    {
        requeue_preparation(tx, s, next, prepared, at).await?;
    }
    transition_audit(tx, s, current, next, event, reason, attribution).await?;
    Ok(next)
}

async fn requeue_preparation(
    tx: &mut Tx<'_>,
    s: Scope,
    next: TaskStatus,
    prepared: &PreparedAttempt,
    at: UtcTimestamp,
) -> Result<(), WorkflowFailure> {
    let id = DomainEventId::generate();
    sqlx::query(
        "INSERT INTO linex.task_transition_intents
          (id, organization_id, project_id, task_id, task_revision, kind, available_at,
           attempt_type, settings_number, branch_lineage_id, superseded_lineage_id, execution_id)
         SELECT $1, organization_id, project_id, task_id, $5, kind, GREATEST(available_at, $7),
           attempt_type, settings_number, branch_lineage_id, superseded_lineage_id, execution_id
         FROM linex.task_transition_intents
         WHERE organization_id = $2 AND project_id = $3 AND task_id = $4
           AND task_revision = $6 AND kind = 'prepare_attempt'",
    )
    .bind(id.as_uuid())
    .bind(s.org.as_uuid())
    .bind(s.project.as_uuid())
    .bind(next.id.as_uuid())
    .bind(next.revision.get())
    .bind(prepared.revision)
    .bind(at.as_offset_datetime())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    enqueue(
        tx,
        s.org,
        id,
        linex_application::workflow::jobs::TaskJobKind::PrepareAttempt,
    )
    .await
}

struct AttemptIntent {
    kind: AttemptType,
    settings_number: i64,
    lineage: uuid::Uuid,
    superseded: Option<uuid::Uuid>,
}

async fn prepare_attempt(
    tx: &mut Tx<'_>,
    s: Scope,
    task: TaskStatus,
    row: &PgRow,
    kind: AttemptType,
) -> Result<AttemptIntent, WorkflowFailure> {
    let prior = sqlx::query_as::<_, (i64, uuid::Uuid)>(
        "SELECT settings_number,branch_lineage_id FROM linex.task_transition_intents
         WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND kind='prepare_attempt'
         ORDER BY task_revision DESC LIMIT 1",
    )
    .bind(s.org.as_uuid())
    .bind(s.project.as_uuid())
    .bind(task.id.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let new_lineage = || DomainEventId::generate().as_uuid();
    let (settings_number, lineage, superseded) = if kind == AttemptType::Restart {
        let head = sqlx::query_scalar::<_, i64>(
            "SELECT number FROM linex.project_settings_heads WHERE organization_id=$1 AND project_id=$2",
        )
        .bind(s.org.as_uuid()).bind(s.project.as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?
        .ok_or(WorkflowFailure::PrerequisiteUnavailable)?;
        (head, new_lineage(), prior.map(|(_, lineage)| lineage))
    } else if let Some((number, lineage)) = prior {
        (number, lineage, None)
    } else {
        let previous_number = sqlx::query_scalar::<_, i64>(
            "SELECT settings_number FROM linex.executions
             WHERE organization_id=$1 AND project_id=$2 AND task_id=$3
             ORDER BY attempt_number DESC LIMIT 1",
        )
        .bind(s.org.as_uuid())
        .bind(s.project.as_uuid())
        .bind(task.id.as_uuid())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let number = previous_number.unwrap_or(row.try_get("settings_number").map_err(internal)?);
        (number, new_lineage(), None)
    };
    Ok(AttemptIntent {
        kind,
        settings_number,
        lineage,
        superseded,
    })
}

async fn append_intent(
    tx: &mut Tx<'_>,
    s: Scope,
    row: &PgRow,
    task: TaskStatus,
    execution: Option<ExecutionId>,
    intent: TaskIntent,
    at: UtcTimestamp,
) -> Result<(), WorkflowFailure> {
    let job = linex_application::workflow::jobs::TaskJobKind::from_intent(&intent);
    let effect = linex_application::workflow::outbox::EffectKind::from_intent(&intent);
    let (kind, attempt, delay) = match intent {
        TaskIntent::PrepareAttempt(kind, delay) => (
            "prepare_attempt",
            Some(prepare_attempt(tx, s, task, row, kind).await?),
            delay.map_or(0, |value| value.seconds),
        ),
        TaskIntent::ProvisionWorker => ("provision_worker", None, 0),
        TaskIntent::RunReadiness => ("run_readiness", None, 0),
        TaskIntent::RunImplementation => ("run_implementation", None, 0),
        TaskIntent::VerifyAndPublish => ("verify_and_publish", None, 0),
        TaskIntent::CleanupWorker => ("cleanup_worker", None, 0),
        TaskIntent::VerifyMerge => ("verify_merge", None, 0),
        TaskIntent::MergePullRequest => ("merge_pull_request", None, 0),
        TaskIntent::PlaneRunning => ("plane_running", None, 0),
        TaskIntent::PlaneFeedback => ("plane_feedback", None, 0),
        TaskIntent::PlaneReview => ("plane_review", None, 0),
        TaskIntent::PlaneCompleted => ("plane_completed", None, 0),
        TaskIntent::PlaneFailed => ("plane_failed", None, 0),
        TaskIntent::PlaneClearTransient => ("plane_clear_transient", None, 0),
        TaskIntent::PlaneClearRecoveryLabels => ("plane_clear_recovery_labels", None, 0),
    };
    let at = at
        .as_offset_datetime()
        .checked_add(time::Duration::seconds(i64::from(delay)))
        .ok_or(HistoryError::Inconsistent)?;
    let id = DomainEventId::generate();
    sqlx::query(
        "INSERT INTO linex.task_transition_intents
         (id,organization_id,project_id,task_id,task_revision,kind,available_at,attempt_type,
          settings_number,branch_lineage_id,superseded_lineage_id,execution_id)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
    )
    .bind(id.as_uuid())
    .bind(s.org.as_uuid())
    .bind(s.project.as_uuid())
    .bind(task.id.as_uuid())
    .bind(task.revision.get())
    .bind(kind)
    .bind(at)
    .bind(attempt.as_ref().map(|a| a.kind.as_str()))
    .bind(attempt.as_ref().map(|a| a.settings_number))
    .bind(attempt.as_ref().map(|a| a.lineage))
    .bind(attempt.and_then(|a| a.superseded))
    .bind(execution.map(ExecutionId::as_uuid))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    if let Some(kind) = job {
        enqueue(tx, s.org, id, kind).await?;
    } else if let Some(kind) = effect {
        super::outbox::issue(tx, s.org, id, kind).await?;
    }
    Ok(())
}

async fn transition_audit(
    tx: &mut Tx<'_>,
    s: Scope,
    prior: TaskStatus,
    next: TaskStatus,
    event: DomainEventId,
    reason: &str,
    attribution: Attribution<'_>,
) -> Result<(), WorkflowFailure> {
    let actor_type = if s.actor.is_some() {
        "authenticated_user"
    } else {
        "system"
    };
    let effective_scope = if attribution.admin_reason.is_some() {
        "platform_organization"
    } else {
        "organization"
    };
    let action = if attribution.command.is_some() && s.actor.is_some() {
        "workflow.command_record"
    } else {
        "workflow.execution_append"
    };
    let before = serde_json::json!({"lifecycle": prior.lifecycle.as_str(), "revision": prior.revision.get()});
    let after = serde_json::json!({
        "record_id": next.id.to_string(), "event_id": event.to_string(),
        "lifecycle": next.lifecycle.as_str(), "revision": next.revision.get(), "reason_code": reason,
    });
    sqlx::query(
        "INSERT INTO linex.audit_events
         (id,actor_type,actor_user_id,actor_system,effective_scope,organization_id,project_id,action,
          target_type,target_id,before_state,after_state,reason,correlation_id,occurred_at)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,'project',$7,$9::jsonb,$10::jsonb,$11,$12,clock_timestamp())",
    )
    .bind(linex_domain::AuditEventId::generate().as_uuid()).bind(actor_type).bind(s.actor.map(linex_domain::UserId::as_uuid))
    .bind(s.actor.is_none().then_some("manager")).bind(effective_scope).bind(s.org.as_uuid())
    .bind(s.project.as_uuid()).bind(action).bind(before.to_string()).bind(after.to_string())
    .bind(attribution.admin_reason).bind(s.correlation.as_uuid()).execute(&mut **tx).await.map_err(db)?;
    Ok(())
}

struct PreparedAttempt {
    revision: i64,
    kind: AttemptType,
    settings_number: i64,
    lineage: DomainEventId,
    command: Option<DomainEventId>,
    origin: WorkflowOrigin,
    available_at: time::OffsetDateTime,
}

async fn load_prepared_attempt(
    tx: &mut Tx<'_>,
    s: Scope,
    task: TaskStatus,
) -> Result<Option<PreparedAttempt>, WorkflowFailure> {
    let row = sqlx::query(
        "SELECT i.task_revision,i.attempt_type,i.settings_number,i.branch_lineage_id,e.command_id,e.origin,i.available_at
         FROM linex.task_transition_intents i JOIN linex.task_events e
           ON (e.organization_id,e.project_id,e.task_id,e.revision)=(i.organization_id,i.project_id,i.task_id,i.task_revision)
         WHERE i.organization_id=$1 AND i.project_id=$2 AND i.task_id=$3 AND i.kind='prepare_attempt'
         ORDER BY i.task_revision DESC LIMIT 1",
    )
    .bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(task.id.as_uuid())
    .fetch_optional(&mut **tx).await.map_err(db)?;
    row.map(|r| {
        Ok(PreparedAttempt {
            revision: r.try_get("task_revision").map_err(internal)?,
            kind: AttemptType::parse(r.try_get("attempt_type").map_err(internal)?)?,
            settings_number: r.try_get("settings_number").map_err(internal)?,
            lineage: DomainEventId::from_uuid(r.try_get("branch_lineage_id").map_err(internal)?)
                .map_err(internal)?,
            command: r
                .try_get::<Option<uuid::Uuid>, _>("command_id")
                .map_err(internal)?
                .map(DomainEventId::from_uuid)
                .transpose()
                .map_err(internal)?,
            origin: WorkflowOrigin::parse(r.try_get("origin").map_err(internal)?)?,
            available_at: r.try_get("available_at").map_err(internal)?,
        })
    })
    .transpose()
}
