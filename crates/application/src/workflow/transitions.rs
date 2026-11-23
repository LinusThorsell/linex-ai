//! Task command and verified transition contracts for the Manager control plane.

use linex_domain::{
    CapabilityCode, DomainEventId, OrganizationId, ProjectId, ProviderConnectionId, Revision,
    workflow::{
        HistoryError, TaskCommandKind,
        task::{BranchRecovery, PlaneChange, TaskRejection},
    },
};

use crate::{
    AuthorizationGrant, BoxFuture, CancelTask, Capability, RequestMerge, RestartTask, RetryTask,
    StartTask, SteerTask,
    plane_ingestion::{Eligibility, EligibilityFacts, SchedulingAuthority, evaluate_eligibility},
    ports::providers::{ExternalId, WorkItem, WorkItemState},
};

use super::{CommandRecord, TaskStatus, WorkflowFailure, validate_command_record};

pub trait TaskCommandCapability: Capability {
    const KIND: TaskCommandKind;
}

macro_rules! command_capabilities {
    ($($capability:ty => $kind:ident),+ $(,)?) => {
        $(impl TaskCommandCapability for $capability {
            const KIND: TaskCommandKind = TaskCommandKind::$kind;
        })+
    };
}

command_capabilities!(
    StartTask => Continue, SteerTask => Steer, CancelTask => Cancel,
    RetryTask => Retry, RestartTask => Restart, RequestMerge => Merge,
);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandReceipt {
    pub command_id: DomainEventId,
    pub event_revision: Revision,
    pub replayed: bool,
}

/// A fresh scoped Plane read at a known point in local project/task history.
/// Producers obtain the trigger and automation identity from authorized Manager
/// configuration, never from webhook or browser payload fields.
pub struct CurrentTaskTicket<'a> {
    pub item: &'a WorkItem,
    pub trigger_label: &'a ExternalId,
    pub automation_identity: Option<&'a ExternalId>,
    pub project_revision: Revision,
    pub task_revision: Revision,
}

impl CurrentTaskTicket<'_> {
    /// # Errors
    /// Rejects a stale observation or a read for a different organization,
    /// connection or work item.
    pub fn evaluate(&self, scope: TicketBinding<'_>) -> Result<Eligibility, WorkflowFailure> {
        if self.task_revision != scope.task_revision
            || self.project_revision != scope.project_revision
        {
            return Err(HistoryError::Stale.into());
        }
        let resource = &self.item.resource;
        if resource.scope.organization_id != scope.organization
            || resource.scope.connection_id != scope.connection
            || resource.scope.namespace.as_str() != scope.namespace
            || resource.id.as_str() != scope.work_item
        {
            return Err(WorkflowFailure::Conflict);
        }
        Ok(evaluate_eligibility(&EligibilityFacts {
            item: self.item,
            trigger_label: self.trigger_label,
            automation_identity: self.automation_identity,
            existing_task: false,
            authority: SchedulingAuthority::Current,
        }))
    }
}

#[derive(Clone, Copy)]
pub struct TicketBinding<'a> {
    pub organization: OrganizationId,
    pub connection: ProviderConnectionId,
    pub namespace: &'a str,
    pub work_item: &'a str,
    pub project_revision: Revision,
    pub task_revision: Revision,
}

/// This classifier consumes a provider-neutral independent read. Delivery
/// payload, ID, timestamp and arrival order are deliberately absent.
#[must_use]
pub fn classify_plane_change(
    item: &WorkItem,
    trigger_label: &ExternalId,
    automation_identity: Option<&ExternalId>,
) -> PlaneChange {
    if item.state == WorkItemState::Completed {
        PlaneChange::DoneBeforeMerge
    } else if !item.labels.contains(trigger_label) {
        PlaneChange::TriggerRemoved
    } else if item
        .assignees
        .iter()
        .any(|id| Some(id) != automation_identity)
    {
        PlaneChange::HumanAssigned
    } else {
        PlaneChange::Open
    }
}

/// Retry proof must come from the scoped trusted Git reader. M8 supplies that
/// reader. No ambiguous or unobserved branch is accepted as verified intact.
pub struct CommandFacts<'a> {
    pub ticket: Option<CurrentTaskTicket<'a>>,
    pub branch: BranchRecovery,
}

pub trait TaskCommandRepository: Send + Sync {
    fn execute_task_command<'a, C: TaskCommandCapability>(
        &'a self,
        grant: AuthorizationGrant<C>,
        command: CommandRecord,
        facts: CommandFacts<'a>,
    ) -> BoxFuture<'a, Result<CommandReceipt, WorkflowFailure>>;
}

/// Platform task operations use an explicitly scoped grant and an audit reason.
pub trait PlatformTaskCommandRepository: Send + Sync {
    fn execute_task_command_as_admin<'a, C: TaskCommandCapability>(
        &'a self,
        grant: AuthorizationGrant<C>,
        reason: linex_domain::AdministrativeReason,
        command: CommandRecord,
        facts: CommandFacts<'a>,
    ) -> BoxFuture<'a, Result<CommandReceipt, WorkflowFailure>>;
}

/// # Errors
/// Rejects an invalid grant, malformed command, stale state or unmet prerequisites.
pub async fn execute_command_as_admin<C: TaskCommandCapability>(
    repository: &impl PlatformTaskCommandRepository,
    grant: AuthorizationGrant<C>,
    reason: linex_domain::AdministrativeReason,
    command: CommandRecord,
    facts: CommandFacts<'_>,
) -> Result<CommandReceipt, WorkflowFailure> {
    validate_command_capability::<C>(&command)?;
    repository
        .execute_task_command_as_admin(grant, reason, command, facts)
        .await
}

/// Entry point shared by the browser Start action and resolved bare /linex.
/// A parser or endpoint cannot select a different capability for the same command.
/// # Errors
/// Rejects malformed input, capability mismatches, stale state or denied commands.
pub async fn execute_command<C: TaskCommandCapability>(
    repository: &impl TaskCommandRepository,
    grant: AuthorizationGrant<C>,
    command: CommandRecord,
    facts: CommandFacts<'_>,
) -> Result<CommandReceipt, WorkflowFailure> {
    validate_command_capability::<C>(&command)?;
    repository.execute_task_command(grant, command, facts).await
}

/// # Errors
/// Rejects mismatched capability and malformed immutable source information.
pub fn validate_command_capability<C: TaskCommandCapability>(
    command: &CommandRecord,
) -> Result<(), WorkflowFailure> {
    if C::KIND != command.kind || capability_for_command(command.kind) != C::CODE {
        return Err(crate::TenancyFailure::Forbidden.into());
    }
    validate_command_record(command)?;
    let provider = matches!(
        command.origin,
        linex_domain::workflow::WorkflowOrigin::Plane
            | linex_domain::workflow::WorkflowOrigin::GitHub
    );
    if provider != command.provider_actor_id.is_some() {
        return Err(HistoryError::InvalidInput.into());
    }
    Ok(())
}

#[must_use]
pub const fn capability_for_command(kind: TaskCommandKind) -> CapabilityCode {
    match kind {
        TaskCommandKind::Continue => CapabilityCode::StartTask,
        TaskCommandKind::Steer => CapabilityCode::SteerTask,
        TaskCommandKind::Cancel => CapabilityCode::CancelTask,
        TaskCommandKind::Retry => CapabilityCode::RetryTask,
        TaskCommandKind::Restart => CapabilityCode::RestartTask,
        TaskCommandKind::Merge => CapabilityCode::RequestMerge,
    }
}

impl From<TaskRejection> for WorkflowFailure {
    fn from(value: TaskRejection) -> Self {
        match value {
            TaskRejection::NoOp => Self::StaleObservation,
            TaskRejection::Conflict => Self::Conflict,
            TaskRejection::NotReady => Self::PrerequisiteUnavailable,
            TaskRejection::RestartRequired => Self::RestartRequired,
        }
    }
}

/// Route for a Manager-side observation. Transport routing cannot mint a
/// Manager context. The adapter must still enforce scope, revision and fence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskRoute {
    pub organization: OrganizationId,
    pub project: ProjectId,
    pub task: linex_domain::TaskId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservationOutcome {
    Applied(TaskStatus),
    Stale,
}

/// Current assignment binding obtained by the trusted Supervisor verifier.
/// Matching the expected projection below is necessary in addition to the
/// worker-generation and execution-audience checks at the ingress boundary.
#[derive(Clone, Copy)]
pub struct BoundExecution {
    pub execution: linex_domain::ExecutionId,
    pub expected: linex_domain::workflow::ExecutionExpectation,
}

#[derive(Clone)]
pub struct PullRequestObservation {
    pub organization: OrganizationId,
    pub connection: ProviderConnectionId,
    pub repository: ExternalId,
    pub lineage: DomainEventId,
    pub number: std::num::NonZeroU64,
    pub head: crate::ports::providers::CommitId,
}

/// These facts are produced by trusted verification, after provider I/O. No
/// worker report or provider payload can be deserialized to this contract.
pub enum VerifiedExecutionFact {
    WorkerSelfCheckAndCheckout,
    ReadinessCleanAndReady,
    ClarificationDurable {
        sealed_summary: String,
    },
    AgentExitAndSnapshotSealed,
    ReadyPublication {
        expected_push: crate::ports::providers::CommitId,
        checks: PublicationChecks,
        verified: PullRequestObservation,
    },
    FeedbackDurable {
        sealed_summary: String,
        verified_draft: Option<PullRequestObservation>,
    },
    Failed(linex_domain::workflow::task::ExecutionFailure),
}

/// Independent deterministic checks plus the handling of uncertainty.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PublicationChecks {
    Passed,
    ValidationFailed,
    RequiredEvidenceMissing,
    MaterialUncertainty,
}

pub enum VerifiedTaskSignal<'a> {
    Claim {
        seed: super::ExecutionSeed,
        ticket: CurrentTaskTicket<'a>,
    },
    Execution {
        binding: BoundExecution,
        fact: VerifiedExecutionFact,
    },
    GitHubMerge(PullRequestObservation),
    GitHubClosedUnmerged(PullRequestObservation),
    /// The trusted Git reader established review eligibility for the human author.
    EligibleChangesRequested(PullRequestObservation),
    /// The trusted Git reader independently confirmed a human push on this lineage.
    HumanPush(PullRequestObservation),
    /// A fresh GitHub read confirmed failed required checks on this exact head.
    RequiredChecksFailed(PullRequestObservation),
    CleanupVerified {
        intent: DomainEventId,
    },
    Scheduling(linex_domain::workflow::TaskScheduling),
}

/// A trusted Manager call carries local CAS expectations. Its correlation
/// identity is installed in the transaction and recorded in the task event.
pub struct TaskObservation<'a> {
    pub route: TaskRoute,
    pub expected_revision: Revision,
    pub signal: VerifiedTaskSignal<'a>,
}

pub trait TaskObservationRepository: Send + Sync {
    fn observe_task<'a>(
        &'a self,
        context: crate::TenantContext,
        observation: TaskObservation<'a>,
    ) -> BoxFuture<'a, Result<ObservationOutcome, WorkflowFailure>>;
    fn claim_task_as_admin<'a, C: TaskCommandCapability>(
        &'a self,
        grant: AuthorizationGrant<C>,
        reason: linex_domain::AdministrativeReason,
        observation: TaskObservation<'a>,
    ) -> BoxFuture<'a, Result<ObservationOutcome, WorkflowFailure>>;
}

/// Apply a verified internal observation under a Manager tenant context.
/// # Errors
/// Fails for missing scope, inconsistent input or unmet transition guards.
pub async fn observe_verified_task(
    repository: &impl TaskObservationRepository,
    correlation: linex_domain::CorrelationId,
    observation: TaskObservation<'_>,
) -> Result<ObservationOutcome, WorkflowFailure> {
    let context = manager_context(observation.route, correlation);
    repository.observe_task(context, observation).await
}

fn manager_context(
    route: TaskRoute,
    correlation: linex_domain::CorrelationId,
) -> crate::TenantContext {
    crate::TenantContext::new(
        route.organization,
        linex_domain::Actor::System(linex_domain::SystemActor::Manager),
        correlation,
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MergeRequirements {
    /// A current eligible human review approves this exact head and GitHub
    /// reports all checks and branch protection requirements satisfied.
    Satisfied,
    Pending,
    Conflict,
}

#[derive(Clone)]
pub struct MergeObservation {
    pub route: TaskRoute,
    pub revision: Revision,
    pub command_id: DomainEventId,
    pub pull_request: PullRequestObservation,
    pub requirements: MergeRequirements,
}

/// Resolves the recorded actor, never the author reported in the merge check.
pub trait TaskMergeRepository: crate::ProjectAuthorizationRepository {
    fn merge_command_actor(
        &self,
        context: crate::TenantContext,
        route: TaskRoute,
        command: DomainEventId,
    ) -> BoxFuture<'_, Result<linex_domain::UserId, WorkflowFailure>>;
    fn commit_merge_check(
        &self,
        grant: AuthorizationGrant<RequestMerge>,
        observation: MergeObservation,
    ) -> BoxFuture<'_, Result<ObservationOutcome, WorkflowFailure>>;
    fn commit_merge_check_as_admin(
        &self,
        grant: AuthorizationGrant<RequestMerge>,
        reason: linex_domain::AdministrativeReason,
        observation: MergeObservation,
    ) -> BoxFuture<'_, Result<ObservationOutcome, WorkflowFailure>>;
    fn record_merge_denial(
        &self,
        context: crate::TenantContext,
        observation: MergeObservation,
    ) -> BoxFuture<'_, Result<ObservationOutcome, WorkflowFailure>>;
}

/// Reauthorizes the recorded actor as a current Developer or higher, then
/// requires the persistence transaction to recheck the same authority and
/// bound head before issuing any merge effect intent.
/// # Errors
/// Fails on transient authority lookup errors or invalid observations.
pub async fn recheck_merge(
    repository: &impl TaskMergeRepository,
    correlation: linex_domain::CorrelationId,
    observation: MergeObservation,
) -> Result<ObservationOutcome, WorkflowFailure> {
    use crate::TenancyFailure::{Forbidden, NotFound, OrganizationSuspended};
    let route = observation.route;
    let context = manager_context(route, correlation);
    let user = repository
        .merge_command_actor(context, route, observation.command_id)
        .await?;
    let authenticated =
        crate::AuthenticatedUserContext::from_authenticated_session(user, correlation);
    let grant =
        crate::authorize_project::<RequestMerge>(repository, authenticated, route.project).await;
    match grant {
        Ok(grant) => match repository
            .commit_merge_check(grant, observation.clone())
            .await
        {
            Err(WorkflowFailure::Access(Forbidden | NotFound | OrganizationSuspended)) => {
                repository.record_merge_denial(context, observation).await
            }
            result => result,
        },
        Err(Forbidden | NotFound | OrganizationSuspended) => {
            repository.record_merge_denial(context, observation).await
        }
        Err(error) => Err(error.into()),
    }
}

/// Uses a freshly validated platform allowlist context and the current actor
/// and project locks before committing a delayed administrative merge.
/// # Errors
/// Rejects wrong scope, revoked platform authority, stale state or invalid facts.
pub async fn recheck_merge_as_admin(
    repository: &(impl TaskMergeRepository + crate::PlatformProjectAuthorizationRepository),
    admin: crate::PlatformAdminContext,
    reason: linex_domain::AdministrativeReason,
    observation: MergeObservation,
) -> Result<ObservationOutcome, WorkflowFailure> {
    let grant = crate::authorize_project_as_admin::<RequestMerge>(
        repository,
        admin,
        observation.route.project,
    )
    .await?;
    repository
        .commit_merge_check_as_admin(grant, reason, observation)
        .await
}

/// Claims a prepared attempt with fresh, explicitly scoped platform authority.
/// # Errors
/// Rejects stale state, unrelated commands, wrong capability or invalid facts.
pub async fn observe_admin_claim<C: TaskCommandCapability>(
    repository: &impl TaskObservationRepository,
    grant: AuthorizationGrant<C>,
    reason: linex_domain::AdministrativeReason,
    observation: TaskObservation<'_>,
) -> Result<ObservationOutcome, WorkflowFailure> {
    repository
        .claim_task_as_admin(grant, reason, observation)
        .await
}
