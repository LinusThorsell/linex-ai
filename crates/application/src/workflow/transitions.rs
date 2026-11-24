//! Task command and verified transition contracts for the Manager control plane.

use linex_domain::{
    CapabilityCode, DomainEventId, OrganizationId, ProjectId, ProviderConnectionId, Revision,
    UtcTimestamp,
    workflow::{
        HistoryError, TaskCommandKind,
        task::{BranchRecovery, PlaneChange, TaskFacts, TaskRejection},
    },
};

use crate::{
    AuthorizationGrant, BoxFuture, CancelTask, Capability, RequestMerge, RestartTask, RetryTask,
    StartTask, SteerTask,
    plane_ingestion::{
        Eligibility, EligibilityFacts, PlaneSetupQualification, SchedulingAuthority,
        evaluate_eligibility,
    },
    ports::providers::{ExternalId, WorkItem, WorkItemState},
};

use super::{CommandRecord, TaskStatus, WorkflowFailure, validate_command_record};

/// Redacted result of an independent, resource-bound Plane eligibility read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TicketEligibility {
    Eligible,
    UnrecognizedAssignee,
    Ineligible,
}

/// Projection changes authorized by an independent, already scoped Plane read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TicketProjectionUpdate {
    Preserve,
    InvalidateEligibility,
    RenewEligibility(TicketEligibility),
    AdvanceMetadata(TicketEligibility),
}

impl From<Eligibility> for TicketEligibility {
    fn from(value: Eligibility) -> Self {
        match value {
            Eligibility::Eligible => Self::Eligible,
            Eligibility::UnrecognizedAssignee => Self::UnrecognizedAssignee,
            _ => Self::Ineligible,
        }
    }
}

impl TicketEligibility {
    /// Admits only a recent database-observed verification with current setup
    /// evidence and project revision. Preparation independently checks the ticket.
    #[must_use]
    pub fn is_current(
        observed: UtcTimestamp,
        setup: PlaneSetupQualification,
        now: UtcTimestamp,
        observed_revision: Revision,
        project_revision: Revision,
        latest_setup: Revision,
    ) -> bool {
        const VALIDITY_MICROS: i128 = 120_000_000;
        let age = now.unix_timestamp_micros() - observed.unix_timestamp_micros();
        observed_revision == project_revision
            && setup.operation_number == latest_setup
            && (0..VALIDITY_MICROS).contains(&age)
            && setup.observed_at <= observed
            && crate::project_setup::observation_time_is_current(setup.observed_at, now)
    }

    /// Provider time orders metadata. A verified read orders the local proof
    /// when there is no conflicting or stronger provider ordering evidence.
    #[must_use]
    pub fn qualify_observation(
        self,
        retained_time: Option<UtcTimestamp>,
        provider_time: Option<UtcTimestamp>,
        retained_proof: Option<(Revision, Self)>,
        project_revision: Revision,
        authority: SchedulingAuthority,
    ) -> TicketProjectionUpdate {
        use TicketProjectionUpdate::{
            AdvanceMetadata, InvalidateEligibility, Preserve, RenewEligibility,
        };

        if authority != SchedulingAuthority::Current {
            return match retained_proof {
                Some((_, Self::Eligible | Self::UnrecognizedAssignee)) => InvalidateEligibility,
                _ => Preserve,
            };
        }

        match (retained_time, provider_time) {
            (None, None) => RenewEligibility(self),
            (prior, Some(now)) if prior.is_none_or(|prior| now > prior) => AdvanceMetadata(self),
            (Some(prior), Some(now)) if prior == now => {
                let disagrees = retained_proof.is_some_and(|(revision, verdict)| {
                    revision == project_revision && verdict != self
                });
                RenewEligibility(if disagrees { Self::Ineligible } else { self })
            }
            _ => Preserve,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Eligible => "eligible",
            Self::UnrecognizedAssignee => "unrecognized_assignee",
            Self::Ineligible => "ineligible",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "eligible" => Some(Self::Eligible),
            "unrecognized_assignee" => Some(Self::UnrecognizedAssignee),
            "ineligible" => Some(Self::Ineligible),
            _ => None,
        }
    }

    #[must_use]
    pub const fn permits(self, kind: TaskCommandKind, has_started: bool) -> bool {
        match self {
            Self::Eligible => true,
            Self::UnrecognizedAssignee => {
                has_started && matches!(kind, TaskCommandKind::Continue | TaskCommandKind::Steer)
            }
            Self::Ineligible => false,
        }
    }
}

/// Current prerequisites established independently of browser input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BrowserCommandEvidence {
    pub project_prerequisites_current: bool,
    pub eligibility: Option<TicketEligibility>,
}

impl BrowserCommandEvidence {
    #[must_use]
    pub fn apply(self, mut facts: TaskFacts, kind: TaskCommandKind) -> TaskFacts {
        facts.prerequisites_current = self.project_prerequisites_current;
        facts.start_eligibility_current = self
            .eligibility
            .is_some_and(|ticket| ticket.permits(kind, facts.attempt_started));
        // Before the first attempt there has been no publisher. Once an
        // attempt exists, absence of a PR observation cannot prove ancestry.
        if !facts.attempt_started && !facts.has_pull_request {
            facts.recovery = BranchRecovery::NoRetainedBranch;
        }
        facts
    }
}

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
    pub target: crate::ports::providers::RefName,
    pub route: TaskRoute,
    pub revision: Revision,
    pub command_id: DomainEventId,
    pub pull_request: PullRequestObservation,
    pub requirements: MergeRequirements,
}

#[derive(Clone)]
pub struct MergeJobInput {
    pub target: crate::ports::providers::RefName,
    pub method: linex_domain::MergeMethod,
    pub route: TaskRoute,
    pub revision: Revision,
    pub command_id: DomainEventId,
    pub pull_request: PullRequestObservation,
}

/// Qualifies the current Git observation for the job's exact repository and PR.
/// # Errors
/// Rejects a substituted repository or pull request.
pub fn qualify_merge_check(
    job: MergeJobInput,
    repository: &crate::ports::providers::Resource,
    observed: crate::ports::providers::PullRequestMergeCheck,
) -> Result<MergeObservation, WorkflowFailure> {
    let mut pull_request = job.pull_request;
    if pull_request.organization != repository.scope.organization_id
        || pull_request.connection != repository.scope.connection_id
        || pull_request.repository != repository.id
        || observed.pull_request.repository != *repository
        || observed.pull_request.number != pull_request.number
    {
        return Err(WorkflowFailure::Conflict);
    }
    pull_request.head = observed.pull_request.head;
    let approved = observed
        .approval
        .is_some_and(|approval| approval.eligible_human && approval.head == pull_request.head);
    let requirements = if approved
        && observed.pull_request.target == job.target
        && observed.pull_request.ready
        && observed.checks_satisfied
        && observed.protections_satisfied
    {
        MergeRequirements::Satisfied
    } else {
        MergeRequirements::Pending
    };
    Ok(MergeObservation {
        target: observed.pull_request.target,
        route: job.route,
        revision: job.revision,
        command_id: job.command_id,
        pull_request,
        requirements,
    })
}

/// Resolves the recorded actor, never the author reported in the merge check.
pub trait TaskMergeRepository: crate::ProjectAuthorizationRepository {
    fn merge_job_input(
        &self,
        context: crate::TenantContext,
        lease: super::jobs::JobLease,
    ) -> BoxFuture<'_, Result<Option<MergeJobInput>, WorkflowFailure>>;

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
        lease: Option<super::jobs::JobLease>,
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
        lease: Option<super::jobs::JobLease>,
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
    recheck_merge_inner(repository, correlation, observation, None).await
}

/// Applies a delayed merge observation and settles its exact verification job
/// under the current job fence. Pending requirements leave the job unsettled.
///
/// # Errors
/// Fails on unavailable authorization, invalid observation or storage failure.
pub async fn recheck_merge_for_job(
    repository: &impl TaskMergeRepository,
    correlation: linex_domain::CorrelationId,
    observation: MergeObservation,
    lease: super::jobs::JobLease,
) -> Result<ObservationOutcome, WorkflowFailure> {
    recheck_merge_inner(repository, correlation, observation, Some(lease)).await
}

async fn recheck_merge_inner(
    repository: &impl TaskMergeRepository,
    correlation: linex_domain::CorrelationId,
    observation: MergeObservation,
    lease: Option<super::jobs::JobLease>,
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
            .commit_merge_check(grant, observation.clone(), lease)
            .await
        {
            Err(WorkflowFailure::Access(Forbidden | NotFound | OrganizationSuspended)) => {
                repository
                    .record_merge_denial(context, observation, lease)
                    .await
            }
            result => result,
        },
        Err(Forbidden | NotFound | OrganizationSuspended) => {
            repository
                .record_merge_denial(context, observation, lease)
                .await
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

#[cfg(test)]
mod ticket_eligibility_tests {
    use super::*;

    #[test]
    fn verified_ticket_expiry_and_revision_are_strict() {
        let at = UtcTimestamp::from_unix_timestamp_micros(1_700_000_000_000_000).unwrap();
        let after = |micros: i64| {
            UtcTimestamp::from_unix_timestamp_micros(
                i64::try_from(at.unix_timestamp_micros()).unwrap() + micros,
            )
            .unwrap()
        };
        let project = Revision::new(2).unwrap();
        let old = Revision::new(1).unwrap();
        let setup_number = Revision::new(3).unwrap();
        let current = |setup_at, now, observed_project, latest_setup| {
            TicketEligibility::is_current(
                at,
                PlaneSetupQualification {
                    operation_number: setup_number,
                    observed_at: after(setup_at),
                },
                after(now),
                observed_project,
                project,
                latest_setup,
            )
        };
        assert!(current(0, 119_999_999, project, setup_number));
        assert!(!current(0, 120_000_000, project, setup_number));
        assert!(!current(0, -1, project, setup_number));
        assert!(!current(0, 0, old, setup_number));
        assert!(!current(0, 0, project, Revision::new(4).unwrap()));
        assert!(current(-299_000_000, 1_000_000, project, setup_number));
        assert!(!current(-299_000_000, 1_000_001, project, setup_number));
        assert!(!current(1, 2, project, setup_number));
    }

    #[test]
    fn existing_assignment_only_permits_already_started_continuation() {
        let ticket = TicketEligibility::UnrecognizedAssignee;
        assert!(ticket.permits(TaskCommandKind::Steer, true));
        assert!(ticket.permits(TaskCommandKind::Continue, true));
        assert!(!ticket.permits(TaskCommandKind::Continue, false));
        assert!(!ticket.permits(TaskCommandKind::Retry, true));
        assert!(!ticket.permits(TaskCommandKind::Restart, true));
    }

    #[test]
    fn independent_read_renews_eligibility_separately_from_provider_metadata() {
        use TicketEligibility::{Eligible, Ineligible};
        use TicketProjectionUpdate::{AdvanceMetadata, Preserve, RenewEligibility};

        let older = UtcTimestamp::from_unix_timestamp_micros(1_700_000_000_000_000).unwrap();
        let newer = UtcTimestamp::from_unix_timestamp_micros(1_700_000_001_000_000).unwrap();
        let prior_revision = Revision::new(2).unwrap();
        let current_revision = Revision::new(3).unwrap();
        let proof = Some((current_revision, Eligible));
        for (verdict, retained_time, provider_time, retained_proof, expected) in [
            (Eligible, None, None, proof, RenewEligibility(Eligible)),
            (Ineligible, None, None, proof, RenewEligibility(Ineligible)),
            (
                Eligible,
                None,
                Some(older),
                proof,
                AdvanceMetadata(Eligible),
            ),
            (
                Ineligible,
                Some(older),
                Some(newer),
                proof,
                AdvanceMetadata(Ineligible),
            ),
            (Eligible, Some(newer), Some(older), proof, Preserve),
            (Eligible, Some(newer), None, proof, Preserve),
            (
                Eligible,
                Some(older),
                Some(older),
                proof,
                RenewEligibility(Eligible),
            ),
            (
                Ineligible,
                Some(older),
                Some(older),
                proof,
                RenewEligibility(Ineligible),
            ),
            (
                Eligible,
                Some(older),
                Some(older),
                Some((current_revision, Ineligible)),
                RenewEligibility(Ineligible),
            ),
            (
                Eligible,
                Some(older),
                Some(older),
                Some((prior_revision, Ineligible)),
                RenewEligibility(Eligible),
            ),
            (
                Eligible,
                Some(older),
                Some(older),
                None,
                RenewEligibility(Eligible),
            ),
        ] {
            assert_eq!(
                verdict.qualify_observation(
                    retained_time,
                    provider_time,
                    retained_proof,
                    current_revision,
                    SchedulingAuthority::Current,
                ),
                expected
            );
        }
        assert_eq!(
            Eligible.qualify_observation(
                None,
                Some(newer),
                proof,
                current_revision,
                SchedulingAuthority::ProjectBlocked
            ),
            TicketProjectionUpdate::InvalidateEligibility,
        );
        assert_eq!(
            Eligible.qualify_observation(
                Some(older),
                Some(newer),
                Some((current_revision, Ineligible)),
                current_revision,
                SchedulingAuthority::ProjectBlocked,
            ),
            Preserve,
        );
    }
}
