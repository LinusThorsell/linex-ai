//! Job completion uses the same locked transition entry point as other
//! independently verified Manager observations.

use linex_application::{
    TenancyFailure,
    workflow::{
        jobs::{JobCompletion, JobFailure, JobLease, TaskJobKind},
        outbox::AdmissionMode,
        transitions::{ObservationOutcome, TaskObservation, VerifiedTaskSignal},
    },
};
use linex_domain::{
    DomainEventId,
    workflow::{HistoryError, TaskLifecycle},
};
use sqlx::Row;

use super::{
    BoundExecution, ClaimedTaskJob, CurrentTaskTicket, ExecutionJobInput, ExecutionSeed,
    PostgresPersistence, TenantContext, Tx, VerifiedExecutionFact, WorkflowFailure, begin_job,
    close_lease, db, internal, lock_lease, read_current, scope_job,
};
use crate::workflow::{
    status, task,
    transitions::{
        claims::begin_claim,
        observations::{
            apply_observation_in_transaction, begin_observation, read_execution_input,
            reserve_checkout,
        },
    },
};

pub(super) async fn prepare(
    p: &PostgresPersistence,
    context: TenantContext,
    lease: JobLease,
    seed: ExecutionSeed,
    ticket: CurrentTaskTicket<'_>,
) -> Result<JobCompletion, WorkflowFailure> {
    let Some(job) = read_current(p, context, lease, Some(TaskJobKind::PrepareAttempt)).await?
    else {
        return Ok(JobCompletion::LeaseLost);
    };
    if seed.task_id != job.task.task || seed.expected_task_revision != job.issuing_revision {
        return Err(HistoryError::InvalidInput.into());
    }
    let (mut tx, scope, revoked) =
        match begin_claim(p, context, job.task, job.issuing_revision).await {
            Ok(started) => started,
            Err(error) if access_ended(error) => {
                // The ordinary claim path also denies implicit platform grants.
                // An accessible task with such a grant still needs the admin path.
                return match begin_observation(p, context, job.task).await {
                    Err(denial) if access_ended(denial) => {
                        finish_only(p, context, lease, JobCompletion::Stale).await
                    }
                    Err(denial) => Err(denial),
                    Ok(_) => Err(error),
                };
            }
            Err(error) => return Err(error),
        };
    if job.execution.is_some() {
        // An implicit initial claim records an already fulfilled preparation.
        // Automatic retry also references an execution, but that execution is
        // finished and the current task is queued for a new attempt.
        let current = status(&task(&mut tx, scope, job.task.task).await?)?;
        if !matches!(
            current.lifecycle,
            TaskLifecycle::Queued | TaskLifecycle::RevisionQueued
        ) {
            return finish(tx, context, lease, JobCompletion::Stale).await;
        }
    }
    let outcome = apply_observation_in_transaction(
        &mut tx,
        scope,
        observation(job, VerifiedTaskSignal::Claim { seed, ticket }),
        revoked,
        None,
    )
    .await?;
    finish(tx, context, lease, completion(outcome)).await
}

pub(super) async fn cleanup(
    p: &PostgresPersistence,
    context: TenantContext,
    lease: JobLease,
) -> Result<JobCompletion, WorkflowFailure> {
    let Some(job) = read_current(p, context, lease, Some(TaskJobKind::CleanupWorker)).await? else {
        return Ok(JobCompletion::LeaseLost);
    };
    job.execution.ok_or(HistoryError::Inconsistent)?;
    // Schema 19 still forbids worker/server/generation IDs on every
    // assignment. There is no provider provisioning path. This exact
    // obligation therefore has no external resource to release.
    let (mut tx, scope) = match begin_observation(p, context, job.task).await {
        Ok(started) => started,
        Err(error) if access_ended(error) => {
            return finish_only(p, context, lease, JobCompletion::Completed).await;
        }
        Err(error) => return Err(error),
    };
    let outcome = apply_observation_in_transaction(
        &mut tx,
        scope,
        observation(
            job,
            VerifiedTaskSignal::CleanupVerified {
                intent: lease.route.id,
            },
        ),
        None,
        None,
    )
    .await?;
    let final_outcome = match outcome {
        ObservationOutcome::Applied(status) => JobCompletion::Applied(status.revision),
        ObservationOutcome::Stale => JobCompletion::Completed,
    };
    finish(tx, context, lease, final_outcome).await
}

pub(super) async fn execution_input(
    p: &PostgresPersistence,
    context: TenantContext,
    lease: JobLease,
) -> Result<Option<ExecutionJobInput>, WorkflowFailure> {
    let Some(job) = read_current(p, context, lease, None).await? else {
        return Ok(None);
    };
    if !matches!(
        job.kind,
        TaskJobKind::ProvisionWorker
            | TaskJobKind::RunReadiness
            | TaskJobKind::RunImplementation
            | TaskJobKind::VerifyAndPublish
    ) {
        return Err(HistoryError::InvalidInput.into());
    }
    let (mut tx, scope) = match begin_observation(p, context, job.task).await {
        Ok(started) => started,
        Err(error) if access_ended(error) => return Ok(None),
        Err(error) => return Err(error),
    };
    let input = read_execution_input(&mut tx, scope, job).await?;
    finish_scoped_read(tx, context, lease, input).await
}

pub(super) async fn admit_publication(
    p: &PostgresPersistence,
    lease: JobLease,
    lineage: DomainEventId,
) -> Result<Option<AdmissionMode>, WorkflowFailure> {
    let context = lease.route.manager_context();
    let Some(job) = read_current(p, context, lease, Some(TaskJobKind::VerifyAndPublish)).await?
    else {
        return Ok(None);
    };
    let (mut tx, scope) = begin_observation(p, context, job.task).await?;
    let Some(input) = read_execution_input(&mut tx, scope, job).await? else {
        return Ok(None);
    };
    if input.lineage != lineage || input.phase != linex_domain::workflow::ExecutionPhase::Validating
    {
        return Err(WorkflowFailure::Conflict);
    }
    crate::context::enter_task_job_completion(&mut tx, context, lease.route)
        .await
        .map_err(crate::connections::context_error)?;
    scope_job(&mut tx, lease.route).await?;
    let Some(row) = lock_lease(&mut tx, lease).await? else {
        return Ok(None);
    };
    let marked = row
        .try_get::<Option<i64>, _>("publication_send_fence")
        .map_err(internal)?;
    let live = sqlx::query_scalar::<_, bool>(
        "UPDATE linex.task_jobs SET publication_send_fence=COALESCE(publication_send_fence,fence)
         WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4
           AND kind='verify_and_publish' AND disposition IS NULL AND lease_until>clock_timestamp()
         RETURNING true",
    )
    .bind(lease.route.organization.as_uuid())
    .bind(lease.route.id.as_uuid())
    .bind(lease.owner.as_uuid())
    .bind(lease.fence)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    if live != Some(true) {
        return Ok(None);
    }
    tx.commit().await.map_err(db)?;
    Ok(Some(if marked.is_some() {
        AdmissionMode::Observe
    } else {
        AdmissionMode::Send
    }))
}

pub(super) async fn cleanup_reservation(
    p: &PostgresPersistence,
    context: TenantContext,
    lease: JobLease,
) -> Result<Option<DomainEventId>, WorkflowFailure> {
    let Some(job) = read_current(p, context, lease, Some(TaskJobKind::CleanupWorker)).await? else {
        return Ok(None);
    };
    let execution = job.execution.ok_or(HistoryError::InvalidInput)?;
    let (mut tx, _) = match begin_observation(p, context, job.task).await {
        Ok(started) => started,
        Err(error) if access_ended(error) => return Ok(None),
        Err(error) => return Err(error),
    };
    let reservation = sqlx::query_scalar::<_, uuid::Uuid>(
        "SELECT id FROM linex.execution_assignments
         WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND execution_id=$4 AND disposition='reserved'
         ORDER BY epoch DESC LIMIT 1",
    ).bind(job.task.organization.as_uuid()).bind(job.task.project.as_uuid())
    .bind(job.task.task.as_uuid()).bind(execution.as_uuid())
    .fetch_optional(&mut *tx).await.map_err(db)?
    .map(DomainEventId::from_uuid).transpose().map_err(internal)?;
    finish_scoped_read(tx, context, lease, reservation).await
}

pub(in crate::workflow) async fn finish_scoped_read<T>(
    mut tx: Tx<'_>,
    context: TenantContext,
    lease: JobLease,
    input: Option<T>,
) -> Result<Option<T>, WorkflowFailure> {
    crate::context::enter_task_job_completion(&mut tx, context, lease.route)
        .await
        .map_err(crate::connections::context_error)?;
    scope_job(&mut tx, lease.route).await?;
    if lock_lease(&mut tx, lease).await?.is_none() {
        return Ok(None);
    }
    tx.commit().await.map_err(db)?;
    Ok(input)
}

pub(super) async fn execution(
    p: &PostgresPersistence,
    context: TenantContext,
    lease: JobLease,
    binding: BoundExecution,
    fact: VerifiedExecutionFact,
    reserve: bool,
) -> Result<JobCompletion, WorkflowFailure> {
    use linex_application::workflow::transitions::VerifiedExecutionFact as Fact;
    let expected_kind = match &fact {
        Fact::WorkerSelfCheckAndCheckout => Some(TaskJobKind::ProvisionWorker),
        Fact::ReadinessCleanAndReady | Fact::ClarificationDurable { .. } => {
            Some(TaskJobKind::RunReadiness)
        }
        Fact::AgentExitAndSnapshotSealed => Some(TaskJobKind::RunImplementation),
        Fact::ReadyPublication { .. } | Fact::FeedbackDurable { .. } => {
            Some(TaskJobKind::VerifyAndPublish)
        }
        Fact::Failed(_) => None,
    };
    let Some(job) = read_current(p, context, lease, expected_kind).await? else {
        return Ok(JobCompletion::LeaseLost);
    };
    if !matches!(
        job.kind,
        TaskJobKind::ProvisionWorker
            | TaskJobKind::RunReadiness
            | TaskJobKind::RunImplementation
            | TaskJobKind::VerifyAndPublish
    ) || job.execution != Some(binding.execution)
    {
        return Err(HistoryError::InvalidInput.into());
    }
    let (mut tx, scope) = match begin_observation(p, context, job.task).await {
        Ok(started) => started,
        Err(error) if access_ended(error) => {
            return finish_only(p, context, lease, JobCompletion::Stale).await;
        }
        Err(error) => return Err(error),
    };
    let binding = if reserve {
        let Some(reserved) = reserve_checkout(&mut tx, scope, job, binding).await? else {
            return finish(tx, context, lease, JobCompletion::Stale).await;
        };
        reserved
    } else {
        binding
    };
    let outcome = apply_observation_in_transaction(
        &mut tx,
        scope,
        observation(job, VerifiedTaskSignal::Execution { binding, fact }),
        None,
        None,
    )
    .await?;
    if reserve && matches!(outcome, ObservationOutcome::Stale) {
        // Never publish a reservation without its matching checkout transition.
        tx.rollback().await.map_err(db)?;
        return finish_only(p, context, lease, JobCompletion::Stale).await;
    }
    finish(tx, context, lease, completion(outcome)).await
}

fn observation(job: ClaimedTaskJob, signal: VerifiedTaskSignal<'_>) -> TaskObservation<'_> {
    TaskObservation {
        route: job.task,
        expected_revision: job.issuing_revision,
        signal,
    }
}

fn access_ended(error: WorkflowFailure) -> bool {
    matches!(
        error,
        WorkflowFailure::Access(
            TenancyFailure::Forbidden
                | TenancyFailure::NotFound
                | TenancyFailure::OrganizationSuspended
        )
    )
}

fn completion(outcome: ObservationOutcome) -> JobCompletion {
    match outcome {
        ObservationOutcome::Applied(status) => JobCompletion::Applied(status.revision),
        ObservationOutcome::Stale => JobCompletion::Stale,
    }
}

async fn finish_only(
    p: &PostgresPersistence,
    context: TenantContext,
    lease: JobLease,
    outcome: JobCompletion,
) -> Result<JobCompletion, WorkflowFailure> {
    let tx = begin_job(p, context, lease.route).await?;
    finish(tx, context, lease, outcome).await
}

pub(in crate::workflow) async fn finish(
    mut tx: Tx<'_>,
    context: TenantContext,
    lease: JobLease,
    outcome: JobCompletion,
) -> Result<JobCompletion, WorkflowFailure> {
    crate::context::enter_task_job_completion(&mut tx, context, lease.route)
        .await
        .map_err(crate::connections::context_error)?;
    scope_job(&mut tx, lease.route).await?;
    if lock_lease(&mut tx, lease).await?.is_none() {
        return Ok(JobCompletion::LeaseLost);
    }
    let (disposition, error, revision) = match outcome {
        JobCompletion::Applied(revision) => ("completed", None, Some(revision)),
        JobCompletion::Completed => ("completed", None, None),
        JobCompletion::Stale => ("stale", Some(JobFailure::Stale), None),
        JobCompletion::LeaseLost => return Ok(outcome),
    };
    if !close_lease(&mut tx, lease, Some(disposition), error, 0, revision).await? {
        return Ok(JobCompletion::LeaseLost);
    }
    tx.commit().await.map_err(db)?;
    Ok(outcome)
}
