use super::super::{
    PostgresPersistence, Scope, Tx, db, execution::validate_seed, internal, now, status, task,
};
use super::{
    Attribution, LockedTask,
    claims::begin_claim,
    commands::{begin_admin, command_facts},
    commit_transition,
    git::{matches_pull_request, store_pull_request},
    locked_facts,
};
use linex_application::{
    AuthorizationGrant, BoxFuture, TenancyFailure,
    codex_credentials::execution::queued_scheduling,
    workflow::{
        ExecutionSeed, TaskStatus, WorkflowFailure,
        jobs::{ClaimedTaskJob, ExecutionJobInput},
        transitions::{
            BoundExecution, CommandFacts, ObservationOutcome, PublicationChecks,
            TaskCommandCapability, TaskObservation, TaskObservationRepository, TaskRoute,
            VerifiedExecutionFact, VerifiedTaskSignal,
        },
    },
};
use linex_domain::{
    DomainEventId,
    workflow::{
        AttemptType, HistoryError, TaskCommandKind, TaskLifecycle, WorkflowOrigin,
        task::{BranchRecovery, ReadinessResult, TaskInput, TaskRejection, ValidationResult},
    },
};
use sqlx::{Row, postgres::PgRow};

impl TaskObservationRepository for PostgresPersistence {
    fn observe_task<'a>(
        &'a self,
        context: linex_application::TenantContext,
        observation: TaskObservation<'a>,
    ) -> BoxFuture<'a, Result<ObservationOutcome, WorkflowFailure>> {
        Box::pin(async move {
            let route = observation.route;
            let claims_execution = matches!(observation.signal, VerifiedTaskSignal::Claim { .. });
            let (tx, s, revoked) = if claims_execution {
                begin_claim(self, context, route, observation.expected_revision).await?
            } else {
                let (tx, s) = begin_observation(self, context, route).await?;
                (tx, s, None)
            };
            apply_locked_observation(tx, s, observation, revoked, None).await
        })
    }

    fn claim_task_as_admin<'a, C: TaskCommandCapability>(
        &'a self,
        grant: AuthorizationGrant<C>,
        reason: linex_domain::AdministrativeReason,
        observation: TaskObservation<'a>,
    ) -> BoxFuture<'a, Result<ObservationOutcome, WorkflowFailure>> {
        Box::pin(async move {
            if !matches!(observation.signal, VerifiedTaskSignal::Claim { .. }) {
                return Err(HistoryError::InvalidInput.into());
            }
            let route = observation.route;
            let (mut tx, scope) = begin_admin(self, grant).await?;
            if (scope.org, scope.project) != (route.organization, route.project) {
                return Err(TenancyFailure::Forbidden.into());
            }
            let prepared = sqlx::query_as::<_, (uuid::Uuid, String, String)>(
                "SELECT c.actor_user_id,c.kind,c.authorization_basis
                 FROM linex.task_transition_intents i
                 JOIN linex.task_events e ON (e.organization_id,e.project_id,e.task_id,e.revision)=
                      (i.organization_id,i.project_id,i.task_id,i.task_revision)
                 LEFT JOIN linex.task_commands c ON (c.organization_id,c.project_id,c.task_id,c.id)=
                      (e.organization_id,e.project_id,e.task_id,e.command_id)
                 WHERE i.organization_id=$1 AND i.project_id=$2 AND i.task_id=$3 AND i.kind='prepare_attempt'
                 ORDER BY i.task_revision DESC LIMIT 1",
            ).bind(scope.org.as_uuid()).bind(scope.project.as_uuid()).bind(route.task.as_uuid())
            .fetch_optional(&mut *tx).await.map_err(db)?.ok_or(TenancyFailure::Forbidden)?;
            if Some(prepared.0) != scope.actor.map(linex_domain::UserId::as_uuid)
                || prepared.1 != C::KIND.as_str()
                || prepared.2 != "platform_admin"
            {
                return Err(TenancyFailure::Forbidden.into());
            }
            apply_locked_observation(tx, scope, observation, None, Some(reason.as_str())).await
        })
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "verify provenance, apply the complete reducer, and commit the corresponding facts together"
)]
async fn apply_observation(
    tx: &mut Tx<'_>,
    s: Scope,
    row: &PgRow,
    locked: &LockedTask,
    signal: VerifiedTaskSignal<'_>,
    admin_reason: Option<&str>,
) -> Result<ObservationOutcome, WorkflowFailure> {
    let mut facts = locked.facts();
    let mut seed = None;
    let mut summary = None;
    let mut pr = None;
    let mut origin = WorkflowOrigin::Manager;
    let mut command = None;
    let input = match signal {
        VerifiedTaskSignal::Claim {
            seed: mut candidate,
            ticket,
        } => {
            facts = command_facts(
                tx,
                s,
                row,
                locked,
                TaskCommandKind::Continue,
                CommandFacts {
                    ticket: Some(ticket),
                    branch: BranchRecovery::Unknown,
                },
            )
            .await?;
            validate_claim(tx, row, locked, &mut candidate).await?;
            facts.requested_attempt = candidate.attempt_type;
            command = candidate.command_id;
            if matches!(
                locked.status.lifecycle,
                TaskLifecycle::Queued | TaskLifecycle::RevisionQueued
            ) && !super::super::secrets::claim_ready(tx, s, candidate.settings_revision).await?
            {
                TaskInput::SetScheduling(linex_domain::workflow::TaskScheduling::paused(
                    linex_domain::workflow::PauseReason::SecretUnavailable,
                    None,
                ))
            } else if matches!(
                locked.status.lifecycle,
                TaskLifecycle::Queued | TaskLifecycle::RevisionQueued
            ) && let Some(pause) = super::super::codex_queue::gate(tx, s).await?
            {
                TaskInput::SetScheduling(queued_scheduling(
                    locked.status.scheduling,
                    facts.prerequisites_current,
                    Some(pause),
                ))
            } else {
                seed = Some(candidate);
                TaskInput::Claim
            }
        }
        VerifiedTaskSignal::Execution { binding, fact } => {
            let Some((id, runtime)) = locked.execution else {
                return Ok(ObservationOutcome::Stale);
            };
            if id != binding.execution || runtime.check_expected(binding.expected).is_err() {
                return Ok(ObservationOutcome::Stale);
            }
            match fact {
                VerifiedExecutionFact::WorkerSelfCheckAndCheckout => {
                    if binding.expected.assignment_id.is_none() {
                        return Ok(ObservationOutcome::Stale);
                    }
                    TaskInput::WorkerCheckoutVerified
                }
                VerifiedExecutionFact::ReadinessCleanAndReady => {
                    TaskInput::Readiness(ReadinessResult::ReadyWithCleanCheckout)
                }
                VerifiedExecutionFact::ClarificationDurable { sealed_summary } => {
                    summary = Some(sealed_summary);
                    TaskInput::Readiness(ReadinessResult::ClarificationDurable)
                }
                VerifiedExecutionFact::AgentExitAndSnapshotSealed => {
                    TaskInput::AgentExitAndSnapshotSealed
                }
                VerifiedExecutionFact::ReadyPublication {
                    expected_push,
                    checks,
                    verified,
                } => {
                    if expected_push != verified.head || checks != PublicationChecks::Passed {
                        return Ok(ObservationOutcome::Stale);
                    }
                    pr = Some(verified);
                    TaskInput::Validation(ValidationResult::ReadyPullRequestVerified)
                }
                VerifiedExecutionFact::FeedbackDurable {
                    sealed_summary,
                    verified_draft,
                } => {
                    summary = Some(sealed_summary);
                    pr = verified_draft;
                    TaskInput::Validation(ValidationResult::FeedbackDurable)
                }
                VerifiedExecutionFact::Failed(failure) => {
                    facts.prerequisites_current = project_is_enabled(tx, s).await?;
                    if let Some(class) = failure.retry_class() {
                        facts.automatic_retries =
                            automatic_retry_count(tx, s, locked.status, class.reason()).await?;
                    }
                    TaskInput::ExecutionFailed(failure)
                }
            }
        }
        VerifiedTaskSignal::GitHubMerge(observation) => {
            if !matches_pull_request(locked.pull_request.as_ref(), &observation) {
                return Ok(ObservationOutcome::Stale);
            }
            origin = WorkflowOrigin::GitHub;
            pr = Some(observation);
            TaskInput::GitHubMergeVerified
        }
        VerifiedTaskSignal::GitHubClosedUnmerged(observation) => {
            if !matches_pull_request(locked.pull_request.as_ref(), &observation) {
                return Ok(ObservationOutcome::Stale);
            }
            origin = WorkflowOrigin::GitHub;
            pr = Some(observation);
            TaskInput::GitHubClosedUnmerged
        }
        VerifiedTaskSignal::EligibleChangesRequested(observation) => {
            if !matches_pull_request(locked.pull_request.as_ref(), &observation)
                || locked
                    .pull_request
                    .as_ref()
                    .is_none_or(|pr| pr.head != observation.head)
            {
                return Ok(ObservationOutcome::Stale);
            }
            origin = WorkflowOrigin::GitHub;
            facts.prerequisites_current = project_is_enabled(tx, s).await?;
            TaskInput::ReviewChangesRequested
        }
        VerifiedTaskSignal::HumanPush(observation) => {
            if !matches_pull_request(locked.pull_request.as_ref(), &observation)
                || locked
                    .pull_request
                    .as_ref()
                    .is_none_or(|pr| pr.head == observation.head)
            {
                return Ok(ObservationOutcome::Stale);
            }
            origin = WorkflowOrigin::GitHub;
            pr = Some(observation);
            TaskInput::HumanPushVerified
        }
        VerifiedTaskSignal::RequiredChecksFailed(observation) => {
            if !matches_pull_request(locked.pull_request.as_ref(), &observation)
                || locked
                    .pull_request
                    .as_ref()
                    .is_none_or(|pr| pr.head != observation.head)
            {
                return Ok(ObservationOutcome::Stale);
            }
            origin = WorkflowOrigin::GitHub;
            facts.prerequisites_current = project_is_enabled(tx, s).await?;
            let repaired_since_human_push = check_repair_spent(tx, s, locked.status).await?;
            TaskInput::RequiredChecksFailed {
                repaired_since_human_push,
            }
        }
        VerifiedTaskSignal::CleanupVerified { intent } => {
            let matches: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM linex.task_transition_intents WHERE organization_id=$1 AND project_id=$2
                 AND task_id=$3 AND id=$4 AND task_revision=$5 AND kind='cleanup_worker')",
            ).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(locked.status.id.as_uuid())
                .bind(intent.as_uuid()).bind(locked.status.revision.get()).fetch_one(&mut **tx).await.map_err(db)?;
            if !matches {
                return Ok(ObservationOutcome::Stale);
            }
            TaskInput::CleanupVerified
        }
        VerifiedTaskSignal::Scheduling(scheduling) => {
            facts.prerequisites_current = project_is_enabled(tx, s).await?;
            if scheduling == linex_domain::workflow::TaskScheduling::ELIGIBLE
                && matches!(
                    locked.status.scheduling.reason,
                    Some(
                        linex_domain::workflow::PauseReason::CredentialRateLimited
                            | linex_domain::workflow::PauseReason::CredentialUnhealthy
                    )
                )
                && let Some(prepared) = &locked.prepared
            {
                command = prepared.command;
                origin = prepared.origin;
            }
            TaskInput::SetScheduling(scheduling)
        }
    };
    if let Some(verified) = &pr
        && Some(verified.lineage) != locked.prepared.as_ref().map(|p| p.lineage)
    {
        return Ok(ObservationOutcome::Stale);
    }
    if summary
        .as_ref()
        .is_some_and(|text| text.len() > 65_536 || text.contains('\0'))
    {
        return Err(HistoryError::InvalidInput.into());
    }
    let transition = match locked.decide(facts, input) {
        Ok(transition) => transition,
        Err(TaskRejection::NoOp) => return Ok(ObservationOutcome::Stale),
        Err(error) => return Err(error.into()),
    };
    let reason = transition.reason;
    let next = commit_transition(
        tx,
        s,
        row,
        locked,
        transition,
        Attribution {
            origin,
            command,
            delivery: None,
            admin_reason,
            terminal_summary: summary.as_deref(),
        },
        seed,
    )
    .await?;
    if let Some(verified) = &pr
        && reason != linex_domain::workflow::task::TaskReason::InvariantViolation
    {
        store_pull_request(tx, s, next, verified).await?;
    }
    Ok(ObservationOutcome::Applied(next))
}

pub(in crate::workflow) async fn project_is_enabled(
    tx: &mut Tx<'_>,
    s: Scope,
) -> Result<bool, WorkflowFailure> {
    sqlx::query_scalar(
        "SELECT lifecycle_state='enabled' FROM linex.projects WHERE organization_id=$1 AND id=$2",
    )
    .bind(s.org.as_uuid())
    .bind(s.project.as_uuid())
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

async fn validate_claim(
    tx: &mut Tx<'_>,
    row: &PgRow,
    locked: &LockedTask,
    seed: &mut ExecutionSeed,
) -> Result<(), WorkflowFailure> {
    if seed.task_id != locked.status.id || seed.expected_task_revision != locked.status.revision {
        return Err(HistoryError::Stale.into());
    }
    if let Some(prepared) = &locked.prepared {
        if prepared.available_at > now(tx).await?.as_offset_datetime()
            || seed.settings_number.get() != prepared.settings_number
            || seed.attempt_type != prepared.kind
            || prepared.revision > locked.status.revision.get()
        {
            return Err(WorkflowFailure::Conflict);
        }
        seed.origin = prepared.origin;
        seed.command_id = prepared.command;
    } else {
        if seed.attempt_type != AttemptType::Readiness
            || seed.settings_number.get()
                != row.try_get::<i64, _>("settings_number").map_err(internal)?
        {
            return Err(WorkflowFailure::Conflict);
        }
        seed.origin = WorkflowOrigin::Plane;
        seed.command_id = None;
    }
    validate_seed(seed)
}

async fn automatic_retry_count(
    tx: &mut Tx<'_>,
    s: Scope,
    task: TaskStatus,
    reason: linex_domain::workflow::task::TaskReason,
) -> Result<u32, WorkflowFailure> {
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM linex.task_events e WHERE e.organization_id=$1 AND e.project_id=$2 AND e.task_id=$3
         AND e.reason_code=$4 AND e.revision>COALESCE((
             SELECT MAX(c.revision) FROM linex.task_events c WHERE c.organization_id=e.organization_id
             AND c.project_id=e.project_id AND c.task_id=e.task_id AND c.command_id IS NOT NULL
             AND c.reason_code IN ('start_requested','continuation_requested','steer_requested','retry_requested','restart_requested')
         ), 0)",
    ).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(task.id.as_uuid()).bind(reason.as_str()).fetch_one(&mut **tx).await.map_err(db)?;
    u32::try_from(count).map_err(internal)
}

pub(in crate::workflow) async fn begin_observation(
    repository: &PostgresPersistence,
    context: linex_application::TenantContext,
    route: TaskRoute,
) -> Result<(Tx<'_>, Scope), WorkflowFailure> {
    if route.organization != context.organization_id() {
        return Err(TenancyFailure::Forbidden.into());
    }
    let mut tx = crate::context::begin_tenant(&repository.pool, context)
        .await
        .map_err(crate::connections::context_error)?;
    sqlx::query("SELECT pg_catalog.set_config('linex.workflow_project',$1,true)")
        .bind(route.project.to_string())
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let active = sqlx::query_scalar::<_, bool>(
        "SELECT lifecycle_state='active' FROM linex.organizations WHERE id=$1 FOR SHARE",
    )
    .bind(route.organization.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    if active != Some(true) {
        return Err(TenancyFailure::OrganizationSuspended.into());
    }
    #[cfg(test)]
    crate::context::pause_after_organization_lock(route.organization).await;
    let locked_project: Option<i64> = sqlx::query_scalar(
                "SELECT revision FROM linex.projects WHERE organization_id=$1 AND id=$2 AND ordinary_access FOR UPDATE",
            ).bind(route.organization.as_uuid()).bind(route.project.as_uuid())
                .fetch_optional(&mut *tx).await.map_err(db)?;
    if locked_project.is_none() {
        return Err(TenancyFailure::NotFound.into());
    }
    let s = Scope {
        org: route.organization,
        project: route.project,
        actor: None,
        correlation: context.correlation_id(),
        generation: 0,
        basis: "manager",
    };
    Ok((tx, s))
}

async fn apply_locked_observation(
    mut tx: Tx<'_>,
    s: Scope,
    observation: TaskObservation<'_>,
    revoked: Option<DomainEventId>,
    admin_reason: Option<&str>,
) -> Result<ObservationOutcome, WorkflowFailure> {
    let outcome =
        apply_observation_in_transaction(&mut tx, s, observation, revoked, admin_reason).await?;
    tx.commit().await.map_err(db)?;
    Ok(outcome)
}

pub(in crate::workflow) async fn apply_observation_in_transaction(
    tx: &mut Tx<'_>,
    s: Scope,
    observation: TaskObservation<'_>,
    revoked: Option<DomainEventId>,
    admin_reason: Option<&str>,
) -> Result<ObservationOutcome, WorkflowFailure> {
    let row = task(tx, s, observation.route.task).await?;
    let current = status(&row)?;
    if current.revision != observation.expected_revision
        || current.lifecycle == TaskLifecycle::Completed
    {
        return Ok(ObservationOutcome::Stale);
    }
    let locked = locked_facts(tx, s, current).await?;
    if let Some(revoked) = revoked {
        let transition = match locked.decide(locked.facts(), TaskInput::PreparationAuthorityRevoked)
        {
            Ok(transition) => transition,
            Err(TaskRejection::NoOp) => return Ok(ObservationOutcome::Stale),
            Err(error) => return Err(error.into()),
        };
        let next = commit_transition(
            tx,
            s,
            &row,
            &locked,
            transition,
            Attribution {
                origin: WorkflowOrigin::Manager,
                command: Some(revoked),
                delivery: None,
                admin_reason: None,
                terminal_summary: None,
            },
            None,
        )
        .await?;
        Ok(ObservationOutcome::Applied(next))
    } else {
        apply_observation(tx, s, &row, &locked, observation.signal, admin_reason).await
    }
}

pub(in crate::workflow) async fn read_execution_input(
    tx: &mut Tx<'_>,
    scope: Scope,
    job: ClaimedTaskJob,
) -> Result<Option<ExecutionJobInput>, WorkflowFailure> {
    let current = status(&task(tx, scope, job.task.task).await?)?;
    if current.revision != job.issuing_revision {
        return Ok(None);
    }
    let locked = locked_facts(tx, scope, current).await?;
    if !locked.execution_history_matches {
        return Err(HistoryError::Inconsistent.into());
    }
    let Some((execution, projection)) = locked.execution else {
        return Ok(None);
    };
    if Some(execution) != job.execution {
        return Ok(None);
    }
    let prepared = locked.prepared.ok_or(HistoryError::Inconsistent)?;
    Ok(Some(ExecutionJobInput {
        binding: BoundExecution {
            execution,
            expected: projection.into(),
        },
        lineage: prepared.lineage,
        phase: projection.phase,
    }))
}

pub(in crate::workflow) async fn reserve_checkout(
    tx: &mut Tx<'_>,
    scope: Scope,
    job: ClaimedTaskJob,
    binding: BoundExecution,
) -> Result<Option<BoundExecution>, WorkflowFailure> {
    let current = status(&task(tx, scope, job.task.task).await?)?;
    if current.revision != job.issuing_revision || current.lifecycle != TaskLifecycle::Provisioning
    {
        return Ok(None);
    }
    let (projection, intact) =
        super::runtime_integrity(tx, scope, current.id, binding.execution).await?;
    if !intact {
        return Err(HistoryError::Inconsistent.into());
    }
    if projection.assignment_id.is_some() || projection.check_expected(binding.expected).is_err() {
        return Ok(None);
    }
    let at = now(tx).await?;
    let projection = super::append_execution_fact(
        tx,
        scope,
        linex_application::workflow::ExecutionWrite {
            task_id: current.id,
            execution_id: binding.execution,
            expected_task_revision: current.revision,
            expected: binding.expected,
            change: linex_domain::workflow::ExecutionAppend::Epoch {
                id: job.lease.route.id,
                revoked: false,
            },
            reason_code: "assignment_reserved".into(),
            stage: None,
            terminal: None,
        },
        WorkflowOrigin::Manager,
        at,
    )
    .await?;
    Ok(Some(BoundExecution {
        expected: projection.into(),
        ..binding
    }))
}

async fn check_repair_spent(
    tx: &mut Tx<'_>,
    s: Scope,
    task: TaskStatus,
) -> Result<bool, WorkflowFailure> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM linex.task_events e WHERE e.organization_id=$1 AND e.project_id=$2 AND e.task_id=$3
            AND e.reason_code='required_check_repair' AND e.revision>COALESCE((
                SELECT MAX(h.revision) FROM linex.task_events h WHERE h.organization_id=e.organization_id
                AND h.project_id=e.project_id AND h.task_id=e.task_id
                AND h.reason_code IN ('human_push_verified','restart_requested')
            ),0))",
    ).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(task.id.as_uuid()).fetch_one(&mut **tx).await.map_err(db)
}
