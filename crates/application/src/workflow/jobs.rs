//! Versioned Manager job protocol. A claim conveys delivery authority only.

use linex_domain::{
    Actor, CorrelationId, DomainEventId, ExecutionId, OrganizationId, Revision, SystemActor,
    UtcTimestamp, workflow::task::TaskIntent,
};

use crate::{BoxFuture, TenantContext};

use super::{
    ExecutionSeed, WorkflowFailure,
    transitions::{BoundExecution, CurrentTaskTicket, TaskRoute, VerifiedExecutionFact},
};

pub const PAYLOAD_VERSION: i32 = 1;
pub const MAX_ATTEMPTS: i16 = 5;
pub const LEASE_SECONDS: i64 = 30;
pub const MAX_LEASE_SECONDS: i64 = 120;
pub const DISPATCH_LIMIT: i64 = 16;

/// Uses the observation made by the database after the row lock is acquired.
/// Persistence still compares the old deadline to database time at the write.
#[must_use]
pub fn renewed_deadline(
    started: UtcTimestamp,
    previous: UtcTimestamp,
    observed: UtcTimestamp,
) -> Option<UtcTimestamp> {
    if observed < started || observed >= previous {
        return None;
    }
    let next = (observed.unix_timestamp_micros() + i128::from(LEASE_SECONDS) * 1_000_000)
        .min(started.unix_timestamp_micros() + i128::from(MAX_LEASE_SECONDS) * 1_000_000);
    if next <= previous.unix_timestamp_micros() {
        return None;
    }
    UtcTimestamp::from_unix_timestamp_micros(i64::try_from(next).ok()?).ok()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskJobKind {
    PrepareAttempt,
    ProvisionWorker,
    RunReadiness,
    RunImplementation,
    VerifyAndPublish,
    CleanupWorker,
    VerifyMerge,
}

impl TaskJobKind {
    #[must_use]
    pub const fn from_intent(intent: &TaskIntent) -> Option<Self> {
        Some(match intent {
            TaskIntent::PrepareAttempt(..) => Self::PrepareAttempt,
            TaskIntent::ProvisionWorker => Self::ProvisionWorker,
            TaskIntent::RunReadiness => Self::RunReadiness,
            TaskIntent::RunImplementation => Self::RunImplementation,
            TaskIntent::VerifyAndPublish => Self::VerifyAndPublish,
            TaskIntent::CleanupWorker => Self::CleanupWorker,
            TaskIntent::VerifyMerge => Self::VerifyMerge,
            TaskIntent::MergePullRequest
            | TaskIntent::PlaneRunning
            | TaskIntent::PlaneFeedback
            | TaskIntent::PlaneReview
            | TaskIntent::PlaneCompleted
            | TaskIntent::PlaneFailed
            | TaskIntent::PlaneClearTransient
            | TaskIntent::PlaneClearRecoveryLabels => return None,
        })
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PrepareAttempt => "prepare_attempt",
            Self::ProvisionWorker => "provision_worker",
            Self::RunReadiness => "run_readiness",
            Self::RunImplementation => "run_implementation",
            Self::VerifyAndPublish => "verify_and_publish",
            Self::CleanupWorker => "cleanup_worker",
            Self::VerifyMerge => "verify_merge",
        }
    }

    #[must_use]
    pub const fn priority(self) -> i16 {
        match self {
            Self::CleanupWorker => 100,
            _ => 0,
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        [
            Self::PrepareAttempt,
            Self::ProvisionWorker,
            Self::RunReadiness,
            Self::RunImplementation,
            Self::VerifyAndPublish,
            Self::CleanupWorker,
            Self::VerifyMerge,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JobRoute {
    pub organization: OrganizationId,
    pub id: DomainEventId,
}

impl JobRoute {
    #[must_use]
    pub fn manager_context(self) -> TenantContext {
        TenantContext::new(
            self.organization,
            Actor::System(SystemActor::Manager),
            CorrelationId::generate(),
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JobLease {
    pub route: JobRoute,
    pub owner: DomainEventId,
    pub fence: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClaimedTaskJob {
    pub lease: JobLease,
    pub kind: TaskJobKind,
    pub task: TaskRoute,
    pub issuing_revision: Revision,
    pub execution: Option<ExecutionId>,
}

#[derive(Clone, Copy)]
pub struct ExecutionJobInput {
    pub binding: BoundExecution,
    pub lineage: DomainEventId,
    pub phase: linex_domain::workflow::ExecutionPhase,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobFailure {
    Unavailable,
    LeaseExpired,
    Released,
    UnsupportedPayload,
    InvalidObservation,
    Stale,
}

impl JobFailure {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unavailable => "unavailable",
            Self::LeaseExpired => "lease_expired",
            Self::Released => "released",
            Self::UnsupportedPayload => "unsupported_payload",
            Self::InvalidObservation => "invalid_observation",
            Self::Stale => "stale",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryDecision {
    RetryAfter(i64),
    DeadLetter,
}

#[must_use]
pub const fn can_claim(attempts: i16) -> bool {
    attempts < MAX_ATTEMPTS
}

#[must_use]
pub fn delivery_failure(id: DomainEventId, attempts: i16, failure: JobFailure) -> DeliveryDecision {
    if attempts >= MAX_ATTEMPTS
        || matches!(
            failure,
            JobFailure::UnsupportedPayload | JobFailure::InvalidObservation | JobFailure::Stale
        )
    {
        return DeliveryDecision::DeadLetter;
    }
    if failure == JobFailure::Released {
        return DeliveryDecision::RetryAfter(0);
    }
    let attempt = u8::try_from(attempts.clamp(0, MAX_ATTEMPTS)).unwrap_or_default();
    let base = 1_i64 << attempt;
    let jitter = i64::from(id.as_uuid().as_bytes()[15 - usize::from(attempt)]) % base;
    DeliveryDecision::RetryAfter(base + jitter)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobCompletion {
    Applied(Revision),
    Completed,
    Stale,
    LeaseLost,
}

pub trait TaskJobRepository: Send + Sync {
    fn due_jobs(&self, kind: TaskJobKind) -> BoxFuture<'_, Result<Vec<JobRoute>, WorkflowFailure>>;

    fn claim_job(
        &self,
        context: TenantContext,
        route: JobRoute,
        owner: DomainEventId,
    ) -> BoxFuture<'_, Result<Option<ClaimedTaskJob>, WorkflowFailure>>;

    fn renew_job(
        &self,
        context: TenantContext,
        lease: JobLease,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>>;

    fn fail_job(
        &self,
        context: TenantContext,
        lease: JobLease,
        reason: JobFailure,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>>;

    /// Reloads the execution and lineage under the current job and task scope.
    fn execution_input(
        &self,
        context: TenantContext,
        lease: JobLease,
    ) -> BoxFuture<'_, Result<Option<ExecutionJobInput>, WorkflowFailure>>;

    fn complete_preparation<'a>(
        &'a self,
        context: TenantContext,
        lease: JobLease,
        seed: ExecutionSeed,
        ticket: CurrentTaskTicket<'a>,
    ) -> BoxFuture<'a, Result<JobCompletion, WorkflowFailure>>;

    fn complete_cleanup(
        &self,
        context: TenantContext,
        lease: JobLease,
    ) -> BoxFuture<'_, Result<JobCompletion, WorkflowFailure>>;

    /// Returns the retained reservation for an exact cleanup obligation.
    fn cleanup_reservation(
        &self,
        context: TenantContext,
        lease: JobLease,
    ) -> BoxFuture<'_, Result<Option<DomainEventId>, WorkflowFailure>>;

    /// Records a reservation and verified checkout together under the original
    /// provision-job lease. A reservation carries no worker or provider identity.
    fn complete_reserved_checkout(
        &self,
        context: TenantContext,
        lease: JobLease,
        binding: BoundExecution,
    ) -> BoxFuture<'_, Result<JobCompletion, WorkflowFailure>>;

    fn complete_execution(
        &self,
        context: TenantContext,
        lease: JobLease,
        binding: BoundExecution,
        fact: VerifiedExecutionFact,
    ) -> BoxFuture<'_, Result<JobCompletion, WorkflowFailure>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renewal_requires_a_live_lease_and_never_crosses_its_absolute_cap() {
        let at =
            |second: i64| UtcTimestamp::from_unix_timestamp_micros(second * 1_000_000).unwrap();
        for (deadline, now, expected) in [
            (30, -1, None),
            (30, 0, None),
            (30, 1, Some(31)),
            (30, 29, Some(59)),
            (30, 30, None),
            (30, 31, None),
            (110, 100, Some(120)),
            (120, 110, None),
        ] {
            assert_eq!(
                renewed_deadline(at(0), at(deadline), at(now)),
                expected.map(at)
            );
        }
    }

    #[test]
    fn delivery_attempt_budget_and_backoff_are_independent_of_task_retries() {
        let id = DomainEventId::generate();
        for (attempt, claimable, delay) in [
            (0, true, Some(1..2)),
            (1, true, Some(2..4)),
            (2, true, Some(4..8)),
            (3, true, Some(8..16)),
            (4, true, Some(16..32)),
            (5, false, None),
        ] {
            assert_eq!(can_claim(attempt), claimable);
            let decision = delivery_failure(id, attempt, JobFailure::Unavailable);
            assert_eq!(
                decision,
                delivery_failure(id, attempt, JobFailure::Unavailable)
            );
            match (decision, delay) {
                (DeliveryDecision::RetryAfter(seconds), Some(range)) => {
                    assert!(range.contains(&seconds));
                }
                (DeliveryDecision::DeadLetter, None) => {}
                value => panic!("unexpected decision: {value:?}"),
            }
        }
        for (failure, decision) in [
            (JobFailure::Released, DeliveryDecision::RetryAfter(0)),
            (JobFailure::UnsupportedPayload, DeliveryDecision::DeadLetter),
            (JobFailure::InvalidObservation, DeliveryDecision::DeadLetter),
            (JobFailure::Stale, DeliveryDecision::DeadLetter),
        ] {
            assert_eq!(delivery_failure(id, 1, failure), decision);
        }
    }
}
