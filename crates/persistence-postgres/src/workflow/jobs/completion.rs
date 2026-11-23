//! Job completion uses the same locked transition entry point as other
//! independently verified Manager observations.

use linex_application::{
    TenancyFailure,
    workflow::{
        jobs::{JobCompletion, JobFailure, JobLease, TaskJobKind},
        transitions::{ObservationOutcome, TaskObservation, VerifiedTaskSignal},
    },
};
use linex_domain::workflow::{HistoryError, TaskLifecycle};

use super::{
    ClaimedTaskJob, CurrentTaskTicket, ExecutionSeed, PostgresPersistence, TenantContext, Tx,
    WorkflowFailure, begin_job, close_lease, db, lock_lease, read_current, scope_job,
};
use crate::workflow::{
    status, task,
    transitions::{
        claims::begin_claim,
        observations::{apply_observation_in_transaction, begin_observation},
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

pub(super) async fn execution(
    p: &PostgresPersistence,
    context: TenantContext,
    lease: JobLease,
    binding: linex_application::workflow::transitions::BoundExecution,
    fact: linex_application::workflow::transitions::VerifiedExecutionFact,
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
    let outcome = apply_observation_in_transaction(
        &mut tx,
        scope,
        observation(job, VerifiedTaskSignal::Execution { binding, fact }),
        None,
        None,
    )
    .await?;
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

async fn finish(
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
