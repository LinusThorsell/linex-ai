//! Task decisions from current, independently established facts.

use super::HistoryError;
use super::{
    AttemptType, ExecutionPhase, PauseReason, SchedulingStatus, TaskCommandKind, TaskLifecycle,
    TaskScheduling,
};
use crate::UtcTimestamp;
use serde::{Deserialize, Serialize};

impl TaskScheduling {
    pub const ELIGIBLE: Self = Self {
        status: SchedulingStatus::Eligible,
        reason: None,
        until: None,
    };
    pub const NOT_APPLICABLE: Self = Self {
        status: SchedulingStatus::NotApplicable,
        reason: None,
        until: None,
    };

    #[must_use]
    pub const fn paused(reason: PauseReason, until: Option<UtcTimestamp>) -> Self {
        Self {
            status: SchedulingStatus::Paused,
            reason: Some(reason),
            until,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecutionFailure {
    Provisioning,
    Network,
    BootstrapInfrastructure,
    CodexProcess,
    CodexProvider,
    Validation,
    AgentBlocker,
    Canceled,
    Unrecoverable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RetryClass {
    Infrastructure,
    Codex,
}
impl RetryClass {
    #[must_use]
    pub const fn reason(self) -> TaskReason {
        match self {
            Self::Infrastructure => TaskReason::InfrastructureRetry,
            Self::Codex => TaskReason::CodexRetry,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetryDelay {
    /// Minimum delay. The job consumer can add jitter using database time.
    pub seconds: u32,
}

impl ExecutionFailure {
    #[must_use]
    pub const fn retry_class(self) -> Option<RetryClass> {
        match self {
            Self::Provisioning | Self::Network | Self::BootstrapInfrastructure => {
                Some(RetryClass::Infrastructure)
            }
            Self::CodexProcess | Self::CodexProvider => Some(RetryClass::Codex),
            Self::Validation | Self::AgentBlocker | Self::Canceled | Self::Unrecoverable => None,
        }
    }

    #[must_use]
    pub const fn automatic_retry(self, previous_automatic_retries: u32) -> Option<RetryDelay> {
        let limit = match self.retry_class() {
            Some(RetryClass::Infrastructure) => 2,
            Some(RetryClass::Codex) => 1,
            None => 0,
        };
        if previous_automatic_retries < limit {
            Some(RetryDelay {
                seconds: 30 << previous_automatic_retries,
            })
        } else {
            None
        }
    }
}

/// Evidence derived from a scoped current read. A webhook's reported fields
/// and delivery identity cannot supply these facts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaneChange {
    Open,
    TriggerRemoved,
    HumanAssigned,
    DoneBeforeMerge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BranchRecovery {
    NoRetainedBranch,
    VerifiedIntact,
    MissingOrDiverged,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadinessResult {
    ReadyWithCleanCheckout,
    ClarificationDurable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValidationResult {
    /// Trusted checks and publication are still outstanding.
    PublishingPending,
    /// Deterministic validation passed, required evidence is verified, no
    /// material uncertainty remains, and GitHub confirms the expected head and ready PR.
    ReadyPullRequestVerified,
    /// Feedback is durable. Any published draft is independently verified.
    FeedbackDurable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MergeCheck {
    /// Current head, human approval and protections were independently rechecked.
    CurrentApprovalAndChecks,
    Pending,
    HeadChanged,
    Conflict,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskInput {
    Command(TaskCommandKind),
    /// Claim using current eligibility/runtime prerequisites and an immutable snapshot.
    Claim,
    /// Established by a trusted verifier after matching the assignment generation
    /// and confirming both self-check and checkout.
    WorkerCheckoutVerified,
    Readiness(ReadinessResult),
    AgentExitAndSnapshotSealed,
    Validation(ValidationResult),
    MergeRechecked(MergeCheck),
    MergeAuthorityRevoked,
    PreparationAuthorityRevoked,
    /// GitHub verified that the task's bound PR merged.
    GitHubMergeVerified,
    GitHubClosedUnmerged,
    ReviewChangesRequested,
    HumanPushVerified,
    RequiredChecksFailed {
        repaired_since_human_push: bool,
    },
    CleanupVerified,
    Plane(PlaneChange),
    DisableBarrier,
    DeleteBarrier,
    SuspendOrganization,
    SetScheduling(TaskScheduling),
    ExecutionFailed(ExecutionFailure),
    InvariantViolation,
}

/// Loaded under the project/task lock. Execution revision, assignment and fence
/// are compared before applying a decision.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "current independent prerequisites are not lifecycle states"
)]
pub struct TaskFacts {
    pub lifecycle: TaskLifecycle,
    pub scheduling: TaskScheduling,
    pub execution: Option<ExecutionPhase>,
    pub attempt_started: bool,
    pub has_pull_request: bool,
    pub prerequisites_current: bool,
    pub start_eligibility_current: bool,
    pub recovery: BranchRecovery,
    pub requested_attempt: AttemptType,
    pub automatic_retries: u32,
    pub readiness_settled: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecutionChange {
    Keep,
    Create(AttemptType),
    Phase(ExecutionPhase),
    Finish(ExecutionPhase),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskIntent {
    PrepareAttempt(AttemptType, Option<RetryDelay>),
    ProvisionWorker,
    RunReadiness,
    RunImplementation,
    VerifyAndPublish,
    CleanupWorker,
    VerifyMerge,
    MergePullRequest,
    PlaneRunning,
    PlaneFeedback,
    PlaneReview,
    PlaneCompleted,
    PlaneFailed,
    PlaneClearTransient,
    PlaneClearRecoveryLabels,
}

vocabulary!(TaskReason {
    StartRequested=>"start_requested", ContinuationRequested=>"continuation_requested",
    SteerRequested=>"steer_requested", RetryRequested=>"retry_requested",
    RestartRequested=>"restart_requested", MergeRequested=>"merge_requested",
    CancelRequested=>"cancel_requested", Claimed=>"claimed", CheckoutVerified=>"checkout_verified",
    ReadinessVerified=>"readiness_verified", SnapshotSealed=>"snapshot_sealed",
    PublishingPending=>"publishing_pending", FeedbackRequired=>"feedback_required",
    ReviewReady=>"review_ready", MergeVerified=>"merge_verified", MergeHeadChanged=>"merge_head_changed",
    MergeConflict=>"merge_conflict", ReviewChangesRequested=>"review_changes_requested",
    HumanPushVerified=>"human_push_verified", RequiredCheckRepair=>"required_check_repair", ChecksFeedback=>"checks_feedback", Merged=>"merged", PullRequestClosed=>"pull_request_closed",
    CleanupVerified=>"cleanup_verified", TriggerRemoved=>"trigger_removed", HumanAssigned=>"human_assigned",
    PlaneDoneBeforeMerge=>"plane_done_before_merge", ProjectDisabled=>"project_disabled",
    ProjectDeleting=>"project_deleting", OrganizationSuspended=>"organization_suspended",
    SchedulingChanged=>"scheduling_changed", InfrastructureRetry=>"infrastructure_retry", CodexRetry=>"codex_retry",
    ExecutionFailed=>"execution_failed", InvariantViolation=>"invariant_violation",
    AuthorityRevoked=>"forbidden"
});

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskTransition {
    pub lifecycle: TaskLifecycle,
    pub scheduling: TaskScheduling,
    pub execution: ExecutionChange,
    pub reason: TaskReason,
    pub intents: Vec<TaskIntent>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskRejection {
    NoOp,
    Conflict,
    NotReady,
    RestartRequired,
}

impl TaskFacts {
    /// # Errors
    /// Returns a stale no-op, a command conflict, a blocked prerequisite or a
    /// requirement for explicit restart. Contradictory current internal facts
    /// produce a fenced failure decision.
    #[allow(
        clippy::too_many_lines,
        reason = "one explicit transition table keeps lifecycle rules reviewable"
    )]
    pub fn decide(self, input: TaskInput) -> Result<TaskTransition, TaskRejection> {
        use ExecutionChange::{Create, Finish, Keep, Phase};
        use TaskIntent as Intent;
        use TaskLifecycle as State;
        use TaskReason as Reason;
        use TaskRejection::{Conflict, NoOp, NotReady};

        if self.lifecycle == State::Completed {
            return Err(if matches!(input, TaskInput::Command(_)) {
                Conflict
            } else {
                NoOp
            });
        }
        if !self.execution_matches_task()
            || input == TaskInput::InvariantViolation
            || (matches!(
                self.lifecycle,
                State::AwaitingReview | State::MergeQueued | State::Merging
            ) && !self.has_pull_request)
        {
            return Ok(self.fail(Reason::InvariantViolation));
        }
        if let TaskInput::Command(kind) = input {
            return self.command(kind);
        }
        let decision = match (self.lifecycle, input) {
            (State::Queued | State::RevisionQueued, TaskInput::Claim) => {
                if !self.prerequisites_current
                    || !self.start_eligibility_current
                    || self.scheduling.status != SchedulingStatus::Eligible
                {
                    return Err(NotReady);
                }
                self.transition(
                    State::Provisioning,
                    Reason::Claimed,
                    Create(self.requested_attempt),
                    vec![Intent::ProvisionWorker, Intent::PlaneRunning],
                )
            }
            (State::Provisioning, TaskInput::WorkerCheckoutVerified) => {
                if matches!(
                    self.requested_attempt,
                    AttemptType::Readiness | AttemptType::Restart
                ) || (self.requested_attempt == AttemptType::Retry && !self.readiness_settled)
                {
                    self.transition(
                        State::Assessing,
                        Reason::CheckoutVerified,
                        Phase(ExecutionPhase::Assessing),
                        vec![Intent::RunReadiness],
                    )
                } else {
                    self.transition(
                        State::Implementing,
                        Reason::CheckoutVerified,
                        Phase(ExecutionPhase::Implementing),
                        vec![Intent::RunImplementation],
                    )
                }
            }
            (State::Assessing, TaskInput::Readiness(ReadinessResult::ReadyWithCleanCheckout)) => {
                self.transition(
                    State::Implementing,
                    Reason::ReadinessVerified,
                    Phase(ExecutionPhase::Implementing),
                    vec![Intent::RunImplementation],
                )
            }
            (State::Implementing, TaskInput::AgentExitAndSnapshotSealed) => self.transition(
                State::Validating,
                Reason::SnapshotSealed,
                Phase(ExecutionPhase::Validating),
                vec![Intent::VerifyAndPublish],
            ),
            (State::Validating, TaskInput::Validation(ValidationResult::PublishingPending)) => {
                return Err(NoOp);
            }
            (State::Assessing, TaskInput::Readiness(ReadinessResult::ClarificationDurable))
            | (State::Validating, TaskInput::Validation(ValidationResult::FeedbackDurable)) => self
                .transition(
                    State::AwaitingFeedback,
                    Reason::FeedbackRequired,
                    Finish(ExecutionPhase::Feedback),
                    vec![Intent::CleanupWorker, Intent::PlaneFeedback],
                ),
            (
                State::Validating,
                TaskInput::Validation(ValidationResult::ReadyPullRequestVerified),
            ) => self.transition(
                State::AwaitingReview,
                Reason::ReviewReady,
                Finish(ExecutionPhase::Succeeded),
                vec![Intent::CleanupWorker, Intent::PlaneReview],
            ),
            (
                State::MergeQueued,
                TaskInput::MergeRechecked(MergeCheck::CurrentApprovalAndChecks),
            ) if self.scheduling.status == SchedulingStatus::Paused => return Err(NotReady),
            (
                State::MergeQueued,
                TaskInput::MergeRechecked(MergeCheck::CurrentApprovalAndChecks),
            ) => self.transition(
                State::Merging,
                Reason::MergeVerified,
                Keep,
                vec![Intent::MergePullRequest],
            ),
            (
                State::MergeQueued | State::Merging,
                TaskInput::MergeRechecked(MergeCheck::HeadChanged),
            ) => self.transition(
                State::AwaitingReview,
                Reason::MergeHeadChanged,
                Keep,
                vec![],
            ),
            (
                State::MergeQueued | State::Merging,
                TaskInput::MergeRechecked(MergeCheck::Conflict),
            ) if !self.prerequisites_current => self.transition(
                State::AwaitingFeedback,
                Reason::MergeConflict,
                Keep,
                vec![Intent::PlaneFeedback],
            ),
            (
                State::MergeQueued | State::Merging,
                TaskInput::MergeRechecked(MergeCheck::Conflict),
            ) => self.queue(
                Reason::MergeConflict,
                AttemptType::ConflictRepair,
                None,
                false,
            ),
            (State::AwaitingReview, TaskInput::ReviewChangesRequested)
                if self.prerequisites_current =>
            {
                self.queue(
                    Reason::ReviewChangesRequested,
                    AttemptType::Revision,
                    None,
                    false,
                )
            }
            (
                State::AwaitingReview | State::MergeQueued | State::Merging,
                TaskInput::HumanPushVerified,
            ) => self.transition(
                State::AwaitingReview,
                Reason::HumanPushVerified,
                Keep,
                vec![],
            ),
            (
                State::AwaitingReview | State::MergeQueued,
                TaskInput::RequiredChecksFailed {
                    repaired_since_human_push: false,
                },
            ) if self.prerequisites_current => self.queue(
                Reason::RequiredCheckRepair,
                AttemptType::CheckRepair,
                None,
                false,
            ),
            (
                State::AwaitingReview | State::MergeQueued,
                TaskInput::RequiredChecksFailed { .. },
            ) => self.transition(
                State::AwaitingFeedback,
                Reason::ChecksFeedback,
                Keep,
                vec![Intent::PlaneFeedback],
            ),
            (_, TaskInput::GitHubMergeVerified) if self.has_pull_request => {
                let mut intents = vec![Intent::PlaneCompleted];
                if self.execution.is_some() {
                    intents.push(Intent::CleanupWorker);
                }
                self.transition(
                    State::Completed,
                    Reason::Merged,
                    self.fence(ExecutionPhase::Canceled),
                    intents,
                )
            }
            (_, TaskInput::GitHubClosedUnmerged) if self.has_pull_request => {
                return self.cancel(Reason::PullRequestClosed);
            }
            (State::Canceling, TaskInput::CleanupVerified) => {
                self.transition(State::Canceled, Reason::CleanupVerified, Keep, vec![])
            }
            (_, TaskInput::Plane(PlaneChange::TriggerRemoved)) => {
                return self.cancel(Reason::TriggerRemoved);
            }
            (_, TaskInput::Plane(PlaneChange::HumanAssigned))
                if !self.attempt_started && !self.has_pull_request =>
            {
                return self.cancel(Reason::HumanAssigned);
            }
            (_, TaskInput::Plane(PlaneChange::DoneBeforeMerge)) => {
                return self.cancel(Reason::PlaneDoneBeforeMerge);
            }
            (
                State::Queued | State::RevisionQueued | State::MergeQueued,
                TaskInput::DisableBarrier,
            ) => return self.cancel(Reason::ProjectDisabled),
            (_, TaskInput::DeleteBarrier) => return self.cancel(Reason::ProjectDeleting),
            (
                State::Queued | State::RevisionQueued | State::MergeQueued,
                TaskInput::SuspendOrganization,
            ) => {
                return self.set_scheduling(
                    TaskScheduling::paused(PauseReason::OrganizationSuspended, None),
                    Reason::OrganizationSuspended,
                );
            }
            (_, TaskInput::SuspendOrganization) => {
                return self.cancel(Reason::OrganizationSuspended);
            }
            (_, TaskInput::SetScheduling(scheduling)) => {
                return self.set_scheduling(scheduling, Reason::SchedulingChanged);
            }
            (_, TaskInput::ExecutionFailed(ExecutionFailure::Canceled))
                if self.execution.is_some() =>
            {
                return self.cancel(Reason::CancelRequested);
            }
            (_, TaskInput::ExecutionFailed(failure))
                if self.execution.is_some() && self.failure_matches_phase(failure) =>
            {
                self.execution_failed(failure)
            }
            (State::Queued | State::RevisionQueued, TaskInput::PreparationAuthorityRevoked) => {
                return self.cancel(Reason::AuthorityRevoked);
            }
            (State::MergeQueued | State::Merging, TaskInput::MergeAuthorityRevoked) => self
                .transition(
                    State::AwaitingReview,
                    Reason::AuthorityRevoked,
                    Keep,
                    vec![],
                ),
            (
                _,
                TaskInput::Plane(_)
                | TaskInput::DisableBarrier
                | TaskInput::MergeRechecked(MergeCheck::Pending)
                | TaskInput::CleanupVerified
                | TaskInput::GitHubClosedUnmerged
                | TaskInput::GitHubMergeVerified
                | TaskInput::ReviewChangesRequested
                | TaskInput::HumanPushVerified
                | TaskInput::RequiredChecksFailed { .. }
                | TaskInput::MergeAuthorityRevoked
                | TaskInput::PreparationAuthorityRevoked,
            ) => return Err(NoOp),
            // A trusted, current execution result for the wrong phase is an
            // invariant failure. Stale results are filtered before this reducer.
            (
                _,
                TaskInput::WorkerCheckoutVerified
                | TaskInput::Readiness(_)
                | TaskInput::AgentExitAndSnapshotSealed
                | TaskInput::Validation(_)
                | TaskInput::ExecutionFailed(_),
            ) => return Ok(self.fail(Reason::InvariantViolation)),
            (
                _,
                TaskInput::Command(_)
                | TaskInput::InvariantViolation
                | TaskInput::Claim
                | TaskInput::MergeRechecked(_),
            ) => return Err(Conflict),
        };
        Ok(decision)
    }

    fn failure_matches_phase(self, failure: ExecutionFailure) -> bool {
        use ExecutionFailure as Fault;
        use TaskLifecycle as State;
        match failure {
            Fault::Provisioning => self.lifecycle == State::Provisioning,
            Fault::BootstrapInfrastructure => matches!(
                self.lifecycle,
                State::Provisioning | State::Assessing | State::Implementing
            ),
            Fault::CodexProcess | Fault::CodexProvider => {
                matches!(self.lifecycle, State::Assessing | State::Implementing)
            }
            Fault::AgentBlocker => matches!(
                self.lifecycle,
                State::Assessing | State::Implementing | State::Validating
            ),
            Fault::Validation => self.lifecycle == State::Validating,
            Fault::Network | Fault::Canceled | Fault::Unrecoverable => true,
        }
    }

    fn execution_matches_task(self) -> bool {
        use ExecutionPhase as Phase;
        use TaskLifecycle as State;
        match self.lifecycle {
            State::Provisioning => self.execution == Some(Phase::Pending),
            State::Assessing => self.execution == Some(Phase::Assessing),
            State::Implementing => self.execution == Some(Phase::Implementing),
            State::Validating => self.execution == Some(Phase::Validating),
            _ => self.execution.is_none(),
        }
    }

    fn command(self, kind: TaskCommandKind) -> Result<TaskTransition, TaskRejection> {
        use ExecutionChange::Keep;
        use TaskCommandKind as Command;
        use TaskIntent as Intent;
        use TaskLifecycle as State;
        use TaskReason as Reason;
        use TaskRejection::{Conflict, NotReady, RestartRequired};

        match (self.lifecycle, kind) {
            (_, Command::Cancel) => self.cancel(Reason::CancelRequested).map_err(|_| Conflict),
            (State::AwaitingReview, Command::Merge) if self.has_pull_request => {
                if !self.prerequisites_current {
                    return Err(NotReady);
                }
                Ok(self.transition(
                    State::MergeQueued,
                    Reason::MergeRequested,
                    Keep,
                    vec![Intent::VerifyMerge],
                ))
            }
            (State::Queued, Command::Continue) => {
                self.check_start()?;
                Ok(self.transition(
                    State::Queued,
                    Reason::StartRequested,
                    Keep,
                    vec![Intent::PrepareAttempt(AttemptType::Readiness, None)],
                ))
            }
            (
                state @ (State::AwaitingFeedback | State::AwaitingReview),
                Command::Continue | Command::Steer,
            ) => {
                self.check_start()?;
                let attempt = if state == State::AwaitingFeedback && !self.has_pull_request {
                    AttemptType::Implementation
                } else {
                    AttemptType::Revision
                };
                let reason = if kind == Command::Steer {
                    Reason::SteerRequested
                } else {
                    Reason::ContinuationRequested
                };
                Ok(self.queue(reason, attempt, None, false))
            }
            (State::Canceled | State::Failed, Command::Retry | Command::Restart) => {
                self.check_start()?;
                if kind == Command::Retry {
                    match self.recovery {
                        BranchRecovery::MissingOrDiverged => return Err(RestartRequired),
                        BranchRecovery::Unknown => return Err(NotReady),
                        BranchRecovery::NoRetainedBranch | BranchRecovery::VerifiedIntact => {}
                    }
                }
                let (reason, attempt) = if kind == Command::Retry {
                    (Reason::RetryRequested, AttemptType::Retry)
                } else {
                    (Reason::RestartRequested, AttemptType::Restart)
                };
                Ok(self.queue(reason, attempt, None, true))
            }
            _ => Err(Conflict),
        }
    }

    fn check_start(self) -> Result<(), TaskRejection> {
        if !self.prerequisites_current || !self.start_eligibility_current {
            return Err(TaskRejection::NotReady);
        }
        Ok(())
    }

    fn cancel(self, reason: TaskReason) -> Result<TaskTransition, TaskRejection> {
        if self.lifecycle.is_terminal() || self.lifecycle == TaskLifecycle::Canceling {
            return Err(TaskRejection::NoOp);
        }
        let mut intents = vec![TaskIntent::PlaneClearTransient];
        let next = if self.execution.is_some() {
            intents.push(TaskIntent::CleanupWorker);
            TaskLifecycle::Canceling
        } else {
            TaskLifecycle::Canceled
        };
        Ok(self.transition(next, reason, self.fence(ExecutionPhase::Canceled), intents))
    }

    fn fail(self, reason: TaskReason) -> TaskTransition {
        let mut intents = vec![TaskIntent::PlaneFailed];
        if self.execution.is_some() {
            intents.push(TaskIntent::CleanupWorker);
        }
        self.transition(
            TaskLifecycle::Failed,
            reason,
            self.fence(ExecutionPhase::Failed),
            intents,
        )
    }

    fn fence(self, outcome: ExecutionPhase) -> ExecutionChange {
        if self.execution.is_some() {
            ExecutionChange::Finish(outcome)
        } else {
            ExecutionChange::Keep
        }
    }

    fn execution_failed(self, failure: ExecutionFailure) -> TaskTransition {
        if self.prerequisites_current
            && let Some(class) = failure.retry_class()
            && let Some(delay) = failure.automatic_retry(self.automatic_retries)
        {
            return self.queue(class.reason(), AttemptType::Retry, Some(delay), false);
        }
        if matches!(
            failure,
            ExecutionFailure::Validation | ExecutionFailure::AgentBlocker
        ) {
            return self.transition(
                TaskLifecycle::AwaitingFeedback,
                TaskReason::FeedbackRequired,
                ExecutionChange::Finish(ExecutionPhase::Feedback),
                vec![TaskIntent::CleanupWorker, TaskIntent::PlaneFeedback],
            );
        }
        self.fail(TaskReason::ExecutionFailed)
    }

    fn queue(
        self,
        reason: TaskReason,
        attempt: AttemptType,
        retry: Option<RetryDelay>,
        recovery: bool,
    ) -> TaskTransition {
        let mut intents = vec![TaskIntent::PrepareAttempt(attempt, retry)];
        if recovery {
            intents.push(TaskIntent::PlaneClearRecoveryLabels);
        }
        if self.execution.is_some() {
            intents.push(TaskIntent::CleanupWorker);
        }
        self.transition(
            TaskLifecycle::RevisionQueued,
            reason,
            self.fence(ExecutionPhase::Failed),
            intents,
        )
    }

    fn set_scheduling(
        self,
        scheduling: TaskScheduling,
        reason: TaskReason,
    ) -> Result<TaskTransition, TaskRejection> {
        if self.lifecycle.is_terminal()
            || self.lifecycle == TaskLifecycle::Canceling
            || scheduling == self.scheduling
        {
            return Err(TaskRejection::NoOp);
        }
        if scheduling.validate(self.lifecycle).is_err()
            || scheduling.status == SchedulingStatus::NotApplicable
            || (scheduling.status == SchedulingStatus::Eligible && !self.prerequisites_current)
        {
            return Err(TaskRejection::NotReady);
        }
        Ok(TaskTransition {
            lifecycle: self.lifecycle,
            scheduling,
            execution: ExecutionChange::Keep,
            reason,
            intents: vec![],
        })
    }

    fn transition(
        self,
        lifecycle: TaskLifecycle,
        reason: TaskReason,
        execution: ExecutionChange,
        intents: Vec<TaskIntent>,
    ) -> TaskTransition {
        use TaskLifecycle as State;
        let scheduling = match lifecycle {
            State::Queued | State::RevisionQueued
                if self.scheduling.status == SchedulingStatus::Paused
                    && self.scheduling.reason != Some(PauseReason::PrerequisitesUnavailable) =>
            {
                self.scheduling
            }
            State::Queued | State::RevisionQueued if !self.prerequisites_current => {
                TaskScheduling::paused(PauseReason::PrerequisitesUnavailable, None)
            }
            State::Queued | State::RevisionQueued => TaskScheduling::ELIGIBLE,
            _ => TaskScheduling::NOT_APPLICABLE,
        };
        TaskTransition {
            lifecycle,
            scheduling,
            execution,
            reason,
            intents,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    use ExecutionChange::{Create, Finish, Keep, Phase};
    use ExecutionPhase as Exec;
    use TaskInput as Input;
    use TaskLifecycle as State;
    use TaskRejection::{Conflict, NoOp, NotReady, RestartRequired};

    const STATES: [State; 14] = [
        State::Queued,
        State::Provisioning,
        State::Assessing,
        State::Implementing,
        State::Validating,
        State::AwaitingFeedback,
        State::AwaitingReview,
        State::RevisionQueued,
        State::MergeQueued,
        State::Merging,
        State::Completed,
        State::Canceling,
        State::Canceled,
        State::Failed,
    ];
    const COMMANDS: [TaskCommandKind; 6] = [
        TaskCommandKind::Continue,
        TaskCommandKind::Steer,
        TaskCommandKind::Cancel,
        TaskCommandKind::Retry,
        TaskCommandKind::Restart,
        TaskCommandKind::Merge,
    ];

    fn facts(lifecycle: State) -> TaskFacts {
        let execution = match lifecycle {
            State::Provisioning => Some(Exec::Pending),
            State::Assessing => Some(Exec::Assessing),
            State::Implementing => Some(Exec::Implementing),
            State::Validating => Some(Exec::Validating),
            _ => None,
        };
        TaskFacts {
            lifecycle,
            execution,
            scheduling: if matches!(lifecycle, State::Queued | State::RevisionQueued) {
                TaskScheduling::ELIGIBLE
            } else {
                TaskScheduling::NOT_APPLICABLE
            },
            attempt_started: lifecycle != State::Queued,
            has_pull_request: matches!(
                lifecycle,
                State::AwaitingReview | State::MergeQueued | State::Merging
            ),
            prerequisites_current: true,
            start_eligibility_current: true,
            recovery: BranchRecovery::NoRetainedBranch,
            requested_attempt: AttemptType::Readiness,
            automatic_retries: 0,
            readiness_settled: false,
        }
    }

    #[test]
    fn every_command_by_lifecycle() {
        use State::{Canceled, Canceling, MergeQueued, Queued, RevisionQueued};
        // Columns follow COMMANDS. None means conflict with no effects.
        let table = [
            [Some(Queued), None, Some(Canceled), None, None, None],
            [None, None, Some(Canceling), None, None, None],
            [None, None, Some(Canceling), None, None, None],
            [None, None, Some(Canceling), None, None, None],
            [None, None, Some(Canceling), None, None, None],
            [
                Some(RevisionQueued),
                Some(RevisionQueued),
                Some(Canceled),
                None,
                None,
                None,
            ],
            [
                Some(RevisionQueued),
                Some(RevisionQueued),
                Some(Canceled),
                None,
                None,
                Some(MergeQueued),
            ],
            [None, None, Some(Canceled), None, None, None],
            [None, None, Some(Canceled), None, None, None],
            [None, None, Some(Canceled), None, None, None],
            [None, None, None, None, None, None],
            [None, None, None, None, None, None],
            [
                None,
                None,
                None,
                Some(RevisionQueued),
                Some(RevisionQueued),
                None,
            ],
            [
                None,
                None,
                None,
                Some(RevisionQueued),
                Some(RevisionQueued),
                None,
            ],
        ];
        for (state, row) in STATES.into_iter().zip(table) {
            for (command, expected) in COMMANDS.into_iter().zip(row) {
                assert_eq!(
                    facts(state)
                        .decide(Input::Command(command))
                        .map(|next| next.lifecycle),
                    expected.ok_or(Conflict),
                    "{state:?} {command:?}"
                );
            }
        }
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "table includes every verified phase and required execution change"
    )]
    fn verified_progression_and_required_execution_changes() {
        let cases = [
            (
                State::Queued,
                Input::Claim,
                State::Provisioning,
                Create(AttemptType::Readiness),
            ),
            (
                State::Provisioning,
                Input::WorkerCheckoutVerified,
                State::Assessing,
                Phase(Exec::Assessing),
            ),
            (
                State::Assessing,
                Input::Readiness(ReadinessResult::ReadyWithCleanCheckout),
                State::Implementing,
                Phase(Exec::Implementing),
            ),
            (
                State::Assessing,
                Input::Readiness(ReadinessResult::ClarificationDurable),
                State::AwaitingFeedback,
                Finish(Exec::Feedback),
            ),
            (
                State::Implementing,
                Input::AgentExitAndSnapshotSealed,
                State::Validating,
                Phase(Exec::Validating),
            ),
            (
                State::Validating,
                Input::Validation(ValidationResult::FeedbackDurable),
                State::AwaitingFeedback,
                Finish(Exec::Feedback),
            ),
            (
                State::Validating,
                Input::Validation(ValidationResult::ReadyPullRequestVerified),
                State::AwaitingReview,
                Finish(Exec::Succeeded),
            ),
            (
                State::MergeQueued,
                Input::MergeRechecked(MergeCheck::CurrentApprovalAndChecks),
                State::Merging,
                Keep,
            ),
            (
                State::MergeQueued,
                Input::MergeRechecked(MergeCheck::HeadChanged),
                State::AwaitingReview,
                Keep,
            ),
            (
                State::Merging,
                Input::MergeRechecked(MergeCheck::HeadChanged),
                State::AwaitingReview,
                Keep,
            ),
            (
                State::Merging,
                Input::MergeRechecked(MergeCheck::Conflict),
                State::RevisionQueued,
                Keep,
            ),
            (
                State::Merging,
                Input::GitHubMergeVerified,
                State::Completed,
                Keep,
            ),
            (
                State::AwaitingReview,
                Input::GitHubMergeVerified,
                State::Completed,
                Keep,
            ),
            (
                State::Canceling,
                Input::CleanupVerified,
                State::Canceled,
                Keep,
            ),
        ];
        for (prior, input, lifecycle, execution) in cases {
            let next = facts(prior).decide(input).unwrap();
            assert_eq!((next.lifecycle, next.execution), (lifecycle, execution));
        }
        let mut continuation = facts(State::Provisioning);
        continuation.requested_attempt = AttemptType::Implementation;
        assert_eq!(
            continuation
                .decide(Input::WorkerCheckoutVerified)
                .unwrap()
                .lifecycle,
            State::Implementing
        );
        assert_eq!(
            facts(State::Validating).decide(Input::Validation(ValidationResult::PublishingPending)),
            Err(NoOp)
        );
        assert_eq!(
            facts(State::MergeQueued).decide(Input::MergeRechecked(MergeCheck::Pending)),
            Err(NoOp)
        );
        assert_eq!(
            facts(State::Validating).decide(Input::GitHubMergeVerified),
            Err(NoOp)
        );
    }

    #[test]
    fn human_changes_preserve_history_and_assignment_after_start() {
        for (state, next, execution) in [
            (State::Queued, State::Canceled, Keep),
            (
                State::Implementing,
                State::Canceling,
                Finish(Exec::Canceled),
            ),
            (State::AwaitingReview, State::Canceled, Keep),
        ] {
            let current = facts(state);
            let removed = current
                .decide(Input::Plane(PlaneChange::TriggerRemoved))
                .unwrap();
            assert_eq!((removed.lifecycle, removed.execution), (next, execution));
            let done = current
                .decide(Input::Plane(PlaneChange::DoneBeforeMerge))
                .unwrap();
            assert_eq!(
                (done.lifecycle, done.reason),
                (next, TaskReason::PlaneDoneBeforeMerge)
            );
            assert_eq!(current.decide(Input::Plane(PlaneChange::Open)), Err(NoOp));
            let assigned = current.decide(Input::Plane(PlaneChange::HumanAssigned));
            if state == State::Queued {
                assert_eq!(assigned.unwrap().lifecycle, State::Canceled);
            } else {
                assert_eq!(assigned, Err(NoOp));
            }
        }
    }

    #[test]
    fn disable_delete_and_suspension_have_distinct_effects() {
        for state in [State::Queued, State::RevisionQueued, State::MergeQueued] {
            let current = facts(state);
            assert_eq!(
                current.decide(Input::DisableBarrier).unwrap().lifecycle,
                State::Canceled
            );
            let paused = current.decide(Input::SuspendOrganization).unwrap();
            assert_eq!(paused.lifecycle, state);
            assert_eq!(
                paused.scheduling.reason,
                Some(PauseReason::OrganizationSuspended)
            );
            assert!(paused.intents.is_empty());
        }
        for state in [
            State::Provisioning,
            State::Assessing,
            State::Implementing,
            State::Validating,
        ] {
            let current = facts(state);
            assert_eq!(current.decide(Input::DisableBarrier), Err(NoOp));
            for barrier in [Input::DeleteBarrier, Input::SuspendOrganization] {
                let canceled = current.decide(barrier).unwrap();
                assert_eq!(canceled.lifecycle, State::Canceling);
                assert_eq!(canceled.execution, Finish(Exec::Canceled));
            }
        }
    }

    #[test]
    fn retry_requires_current_eligibility_and_ancestry_and_respects_class_limits() {
        let mut current = facts(State::Canceled);
        current.recovery = BranchRecovery::MissingOrDiverged;
        assert_eq!(
            current.decide(Input::Command(TaskCommandKind::Retry)),
            Err(RestartRequired)
        );
        assert_eq!(
            current
                .decide(Input::Command(TaskCommandKind::Restart))
                .unwrap()
                .intents[0],
            TaskIntent::PrepareAttempt(AttemptType::Restart, None)
        );
        current.prerequisites_current = false;
        assert_eq!(
            current.decide(Input::Command(TaskCommandKind::Restart)),
            Err(NotReady)
        );
        for (failure, limit) in [
            (ExecutionFailure::Provisioning, 2),
            (ExecutionFailure::Network, 2),
            (ExecutionFailure::BootstrapInfrastructure, 2),
            (ExecutionFailure::CodexProcess, 1),
            (ExecutionFailure::CodexProvider, 1),
            (ExecutionFailure::Validation, 0),
            (ExecutionFailure::AgentBlocker, 0),
            (ExecutionFailure::Canceled, 0),
            (ExecutionFailure::Unrecoverable, 0),
        ] {
            for previous in 0..4 {
                assert_eq!(
                    failure.automatic_retry(previous).map(|delay| delay.seconds),
                    (previous < limit).then_some(30 << previous)
                );
            }
        }
    }

    #[test]
    fn execution_fact_by_lifecycle_matrix() {
        use State::{Assessing, AwaitingFeedback, AwaitingReview, Implementing, Validating};
        type Case = (Input, State, State);
        let cases: [Case; 6] = [
            (
                Input::WorkerCheckoutVerified,
                State::Provisioning,
                Assessing,
            ),
            (
                Input::Readiness(ReadinessResult::ReadyWithCleanCheckout),
                Assessing,
                Implementing,
            ),
            (
                Input::Readiness(ReadinessResult::ClarificationDurable),
                Assessing,
                AwaitingFeedback,
            ),
            (Input::AgentExitAndSnapshotSealed, Implementing, Validating),
            (
                Input::Validation(ValidationResult::FeedbackDurable),
                Validating,
                AwaitingFeedback,
            ),
            (
                Input::Validation(ValidationResult::ReadyPullRequestVerified),
                Validating,
                AwaitingReview,
            ),
        ];
        for (input, valid_prior, next) in cases {
            for state in STATES {
                let decision = facts(state).decide(input);
                if state == State::Completed {
                    assert_eq!(decision, Err(NoOp));
                } else if state == valid_prior {
                    assert_eq!(decision.unwrap().lifecycle, next);
                } else {
                    let failed = decision.unwrap();
                    assert_eq!(failed.lifecycle, State::Failed);
                    assert_eq!(failed.reason, TaskReason::InvariantViolation);
                    assert!(failed.intents.contains(&TaskIntent::PlaneFailed));
                }
            }
        }
    }

    #[test]
    fn required_check_failure_gets_one_repair_before_feedback() {
        let current = facts(State::AwaitingReview);
        let repair = current
            .decide(Input::RequiredChecksFailed {
                repaired_since_human_push: false,
            })
            .unwrap();
        assert_eq!(repair.lifecycle, State::RevisionQueued);
        assert_eq!(
            repair.intents,
            vec![TaskIntent::PrepareAttempt(AttemptType::CheckRepair, None)]
        );
        let feedback = current
            .decide(Input::RequiredChecksFailed {
                repaired_since_human_push: true,
            })
            .unwrap();
        assert_eq!(
            (feedback.lifecycle, feedback.execution),
            (State::AwaitingFeedback, Keep)
        );
        assert_eq!(feedback.intents, vec![TaskIntent::PlaneFeedback]);
        let push = facts(State::MergeQueued)
            .decide(Input::HumanPushVerified)
            .unwrap();
        assert_eq!(push.lifecycle, State::AwaitingReview);
        assert!(push.intents.is_empty());
    }

    proptest! {
        #[test]
        fn invalid_current_phase_fences_without_a_progress_effect(
            state in 0..STATES.len(), phase in 0..4_usize
        ) {
            let mut current = facts(STATES[state]);
            let phase = [Exec::Pending, Exec::Assessing, Exec::Implementing, Exec::Validating][phase];
            prop_assume!(current.lifecycle != State::Completed && current.execution != Some(phase));
            current.execution = Some(phase);
            let next = current.decide(Input::Plane(PlaneChange::Open)).unwrap();
            prop_assert_eq!(next.lifecycle, State::Failed);
            prop_assert_eq!(next.reason, TaskReason::InvariantViolation);
            prop_assert_eq!(next.execution, Finish(Exec::Failed));
            prop_assert_eq!(next.intents, vec![TaskIntent::PlaneFailed, TaskIntent::CleanupWorker]);
        }

        #[test]
        fn completed_and_pending_cleanup_never_schedule_from_a_command(
            command in 0..COMMANDS.len(), has_pull_request in any::<bool>()
        ) {
            for lifecycle in [State::Completed, State::Canceling] {
                let mut current = facts(lifecycle);
                current.has_pull_request = has_pull_request;
                prop_assert_eq!(current.decide(Input::Command(COMMANDS[command])), Err(Conflict));
            }
        }
    }
}
