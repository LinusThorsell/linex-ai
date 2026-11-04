//! Project configuration and lifecycle ports. No provider, transport or SQL types.

use crate::{
    AuthorizationGrant, BoxFuture, ConfigureProjectSettings, IdempotencyInput,
    OrganizationMemberContext, OrganizationOwnerContext, Page, PlatformAdminContext,
    TenancyFailure,
};
use linex_domain::{
    AdministrativeReason, ConnectionOperationId, CredentialVersionId, OrganizationId,
    ProjectCancellation, ProjectId, ProjectLifecycle, ProjectName, ProjectPolicyError,
    ProjectTransition, ProviderConnectionId, Revision, TaskId, UtcTimestamp,
};

/// Connection/discovery observations loaded within the project transaction.
#[derive(Clone, Debug)]
pub struct ProjectPlaneSelectionFacts {
    pub snapshot_is_current: bool,
    pub removed: bool,
    pub operation_state: crate::connections::ConnectionOperationState,
    pub complete: bool,
    pub workspace: String,
    pub current_workspace: String,
    pub operation_revision: Revision,
    pub current_revision: Revision,
    pub credential_version: CredentialVersionId,
    pub current_credential_version: CredentialVersionId,
}
impl ProjectPlaneSelectionFacts {
    #[must_use]
    pub fn selectable(&self, selected_workspace: &str) -> bool {
        self.snapshot_is_current
            && !self.removed
            && self.complete
            && self.operation_state == crate::connections::ConnectionOperationState::Succeeded
            && self.workspace == selected_workspace
            && self.current_workspace == selected_workspace
            && self.operation_revision == self.current_revision
            && self.credential_version == self.current_credential_version
    }
}
#[derive(Clone, Copy, Debug)]
pub struct ProjectGitSelectionFacts {
    pub state: crate::git_connections::state::GitConnectionState,
    pub health: crate::git_connections::state::GitHealthCode,
    pub invalidated: bool,
    pub archived: bool,
    pub disabled: bool,
}
impl ProjectGitSelectionFacts {
    #[must_use]
    pub fn selectable(self) -> bool {
        use crate::git_connections::state::{GitConnectionState, GitHealthCode};
        self.state == GitConnectionState::Active
            && !self.invalidated
            && !matches!(
                self.health,
                GitHealthCode::Removed
                    | GitHealthCode::VerificationRequired
                    | GitHealthCode::Forbidden
            )
    }
    #[must_use]
    pub fn ready(self) -> bool {
        self.selectable()
            && !self.archived
            && !self.disabled
            && self.health == crate::git_connections::state::GitHealthCode::Ready
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectMappings {
    pub plane_connection_id: ProviderConnectionId,
    pub plane_discovery_id: ConnectionOperationId,
    pub plane_workspace: String,
    pub plane_project_id: String,
    pub github_connection_id: ProviderConnectionId,
    pub github_repository_id: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectChoiceKind {
    Plane,
    GitHub,
}
#[derive(Clone, Debug)]
pub struct ProjectChoicePosition {
    pub connection_id: ProviderConnectionId,
    pub external_id: String,
}
#[derive(Clone, Debug)]
pub struct ProjectProviderChoice {
    pub connection_id: ProviderConnectionId,
    pub connection_name: String,
    pub external_id: String,
    pub display_name: String,
    pub plane_discovery_id: Option<ConnectionOperationId>,
    pub plane_workspace: Option<String>,
}
impl ProjectMappings {
    #[must_use]
    pub fn selects_same_resources(&self, other: &Self) -> bool {
        self.plane_connection_id == other.plane_connection_id
            && self.plane_workspace == other.plane_workspace
            && self.plane_project_id == other.plane_project_id
            && self.github_connection_id == other.github_connection_id
            && self.github_repository_id == other.github_repository_id
    }
    /// # Errors
    /// Rejects invalid bounded provider identifiers before persistence.
    pub fn validate(&self) -> Result<(), ProjectFailure> {
        let id = self.plane_project_id.as_bytes();
        if !crate::connections::valid_workspace(&self.plane_workspace)
            || id.len() != 36
            || !id.iter().enumerate().all(|(i, b)| {
                if [8, 13, 18, 23].contains(&i) {
                    *b == b'-'
                } else {
                    b.is_ascii_digit() || (b'a'..=b'f').contains(b)
                }
            })
            || self.github_repository_id <= 0
        {
            return Err(TenancyFailure::InvalidInput.into());
        }
        Ok(())
    }
}

/// Current roles are reloaded under the organization lock. Historical grants
/// locate the operation but cannot authorize it after role revocation.
/// # Errors
/// Rejects Members without the required current project capability.
pub fn require_project_manager(
    owner: bool,
    role: Option<linex_domain::ProjectRole>,
    owner_only: bool,
) -> Result<(), ProjectFailure> {
    if owner || (!owner_only && role == Some(linex_domain::ProjectRole::Operator)) {
        Ok(())
    } else {
        Err(TenancyFailure::Forbidden.into())
    }
}
/// Administration can recover a suspended organization's project, but cannot
/// turn that recovery authority into permission to enable new work.
/// # Errors
/// Refuses enablement for an organization that is not active.
pub fn require_project_enable_authority(
    active: bool,
    transition: ProjectTransition,
) -> Result<(), ProjectFailure> {
    if !active && transition == ProjectTransition::Enable {
        Err(TenancyFailure::OrganizationSuspended.into())
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectReadinessBlocker {
    ProviderMappingsMissing,
    PlaneSelectionUnavailable,
    GitHubSelectionUnavailable,
    SettingsValidationPending,
    PlaneSetupPending,
    PlaneLabelsMissing,
    PlaneStatesInvalid,
    PlaneWebhookSecretMissing,
    PlaneWebhookUnverified,
    PlaneIngestionPending,
    CodexCredentialPending,
    MachineSelectionPending,
    SecretValidationPending,
}
impl ProjectReadinessBlocker {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ProviderMappingsMissing => "provider_mappings_missing",
            Self::PlaneSelectionUnavailable => "plane_selection_unavailable",
            Self::GitHubSelectionUnavailable => "github_selection_unavailable",
            Self::SettingsValidationPending => "settings_validation_pending",
            Self::PlaneSetupPending => "plane_setup_pending",
            Self::PlaneLabelsMissing => "plane_labels_missing",
            Self::PlaneStatesInvalid => "plane_states_invalid",
            Self::PlaneWebhookSecretMissing => "plane_webhook_secret_missing",
            Self::PlaneWebhookUnverified => "plane_webhook_unverified",
            Self::PlaneIngestionPending => "plane_ingestion_pending",
            Self::CodexCredentialPending => "codex_credential_pending",
            Self::MachineSelectionPending => "machine_selection_pending",
            Self::SecretValidationPending => "secret_validation_pending",
        }
    }
}

/// M3.5/M3.6/M5 supply authoritative validators. No public success override.
#[must_use]
pub fn project_readiness(
    mapped: bool,
    plane_available: bool,
    github_available: bool,
) -> Vec<ProjectReadinessBlocker> {
    use ProjectReadinessBlocker as B;
    let mut blockers = Vec::new();
    if mapped {
        if !plane_available {
            blockers.push(B::PlaneSelectionUnavailable);
        }
        if !github_available {
            blockers.push(B::GitHubSelectionUnavailable);
        }
    } else {
        blockers.push(B::ProviderMappingsMissing);
    }
    blockers.extend([
        B::SettingsValidationPending,
        B::PlaneSetupPending,
        B::CodexCredentialPending,
        B::MachineSelectionPending,
        B::SecretValidationPending,
    ]);
    blockers
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectSummary {
    pub id: ProjectId,
    pub organization_id: OrganizationId,
    pub name: ProjectName,
    pub lifecycle: ProjectLifecycle,
    pub revision: Revision,
    pub created_at: UtcTimestamp,
    pub updated_at: UtcTimestamp,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectConfiguration {
    pub project: ProjectSummary,
    pub mappings: Option<ProjectMappings>,
    pub blockers: Vec<ProjectReadinessBlocker>,
}
/// Deliberately excludes provider selections and retained project content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoverableProject {
    pub id: ProjectId,
    pub name: ProjectName,
    pub revision: Revision,
    pub deleted_at: UtcTimestamp,
    pub recovery_deadline: UtcTimestamp,
}
#[derive(Clone, Debug)]
pub struct CreateProjectCommand {
    pub name: ProjectName,
    pub idempotency: IdempotencyInput,
}
#[derive(Clone, Debug)]
pub struct EditProjectCommand {
    pub expected: Revision,
    pub name: ProjectName,
    pub mappings: Option<ProjectMappings>,
}
#[derive(Clone, Debug)]
pub struct TransitionProjectCommand {
    pub expected: Revision,
    pub transition: ProjectTransition,
    pub typed_name: Option<String>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectPagePosition(pub ProjectId);
#[derive(Clone, Debug)]
pub struct ProjectCreation {
    pub project: ProjectSummary,
    pub replayed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectFailure {
    Tenancy(TenancyFailure),
    Policy(ProjectPolicyError),
    PlaneTupleInUse,
}
impl From<TenancyFailure> for ProjectFailure {
    fn from(value: TenancyFailure) -> Self {
        Self::Tenancy(value)
    }
}
impl From<ProjectPolicyError> for ProjectFailure {
    fn from(value: ProjectPolicyError) -> Self {
        Self::Policy(value)
    }
}

/// M4 must replace `BeforeTaskPersistence` with a locked authoritative task query
/// in the same transaction as mapping edits. A zero count is not a readiness claim.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectWorkInterlock {
    BeforeTaskPersistence,
    NonterminalTasks(u64),
}
impl ProjectWorkInterlock {
    #[must_use]
    pub const fn nonterminal_count(self) -> u64 {
        match self {
            Self::BeforeTaskPersistence => 0,
            Self::NonterminalTasks(count) => count,
        }
    }
}
/// Durable lifecycle barrier consumed by later cancellation/grant consumers.
/// Restoring cannot lower either revision or grant generation. Consumers must
/// recheck current authority and hold the project lock before creating new work.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectLifecycleBarrier {
    pub revision: Revision,
    pub grant_generation: Revision,
    pub cancellation: ProjectCancellation,
    pub recorded_at: UtcTimestamp,
}
impl ProjectLifecycleBarrier {
    /// A queued intent accepted before the barrier can never become new work.
    #[must_use]
    pub fn cancels(self, accepted_revision: Revision, queued: bool) -> bool {
        accepted_revision < self.revision
            && (self.cancellation == ProjectCancellation::All
                || (queued && self.cancellation == ProjectCancellation::Queued))
    }
    #[must_use]
    pub fn grant_is_current(self, granted_generation: Revision) -> bool {
        self.grant_generation == granted_generation
    }
}

/// Provider repository identity alone cannot select a project, even if only one
/// candidate currently exists. M4/M8 fill these from persisted task/PR identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PersistedProjectGitRoute {
    pub project_id: ProjectId,
    pub task_id: TaskId,
    pub connection_id: ProviderConnectionId,
    pub repository_id: i64,
    pub branch: String,
    pub pull_request_number: Option<u64>,
}
#[derive(Clone, Copy, Debug)]
pub enum ProjectGitIdentity<'a> {
    Task(TaskId),
    Branch(&'a str),
    PullRequest(u64),
    RepositoryOnly,
}
/// # Errors
/// Missing or ambiguous persisted identities never fall back to repository routing.
pub fn resolve_project_git_route<'a>(
    routes: &'a [PersistedProjectGitRoute],
    connection: ProviderConnectionId,
    repository: i64,
    identity: ProjectGitIdentity<'_>,
) -> Result<&'a PersistedProjectGitRoute, ProjectFailure> {
    let mut matches = routes.iter().filter(|route| {
        route.connection_id == connection
            && route.repository_id == repository
            && match identity {
                ProjectGitIdentity::Task(task) => route.task_id == task,
                ProjectGitIdentity::Branch(branch) => route.branch == branch,
                ProjectGitIdentity::PullRequest(number) => {
                    route.pull_request_number == Some(number)
                }
                ProjectGitIdentity::RepositoryOnly => false,
            }
    });
    let first = matches.next().ok_or(TenancyFailure::NotFound)?;
    if matches.next().is_some() {
        return Err(TenancyFailure::InvalidInput.into());
    }
    Ok(first)
}

pub trait ProjectRepository: Send + Sync {
    fn choices(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        kind: ProjectChoiceKind,
        after: Option<ProjectChoicePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectProviderChoice>, ProjectFailure>>;
    fn list(
        &self,
        member: OrganizationMemberContext,
        after: Option<ProjectPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectSummary>, ProjectFailure>>;
    fn create(
        &self,
        owner: OrganizationOwnerContext,
        command: CreateProjectCommand,
    ) -> BoxFuture<'_, Result<ProjectCreation, ProjectFailure>>;
    fn configuration(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
    ) -> BoxFuture<'_, Result<ProjectConfiguration, ProjectFailure>>;
    fn edit(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        command: EditProjectCommand,
    ) -> BoxFuture<'_, Result<ProjectConfiguration, ProjectFailure>>;
    fn transition(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        command: TransitionProjectCommand,
    ) -> BoxFuture<'_, Result<ProjectSummary, ProjectFailure>>;
    fn delete(
        &self,
        owner: OrganizationOwnerContext,
        project: ProjectId,
        command: TransitionProjectCommand,
    ) -> BoxFuture<'_, Result<RecoverableProject, ProjectFailure>>;
    fn recovery(
        &self,
        owner: OrganizationOwnerContext,
        project: ProjectId,
    ) -> BoxFuture<'_, Result<RecoverableProject, ProjectFailure>>;
    fn restore(
        &self,
        owner: OrganizationOwnerContext,
        project: ProjectId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<ProjectSummary, ProjectFailure>>;
}
/// Cross-tenant administration never appears on the ordinary repository port.
pub trait PlatformProjectRepository: Send + Sync {
    fn choices_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        kind: ProjectChoiceKind,
        after: Option<ProjectChoicePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectProviderChoice>, ProjectFailure>>;
    fn list_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        after: Option<ProjectPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectSummary>, ProjectFailure>>;
    fn create_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        command: CreateProjectCommand,
    ) -> BoxFuture<'_, Result<ProjectCreation, ProjectFailure>>;
    fn configuration_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
    ) -> BoxFuture<'_, Result<ProjectConfiguration, ProjectFailure>>;
    fn edit_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        command: EditProjectCommand,
    ) -> BoxFuture<'_, Result<ProjectConfiguration, ProjectFailure>>;
    fn transition_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        command: TransitionProjectCommand,
    ) -> BoxFuture<'_, Result<ProjectSummary, ProjectFailure>>;
    fn delete_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        command: TransitionProjectCommand,
    ) -> BoxFuture<'_, Result<RecoverableProject, ProjectFailure>>;
    fn recovery_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
    ) -> BoxFuture<'_, Result<RecoverableProject, ProjectFailure>>;
    fn restore_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<ProjectSummary, ProjectFailure>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "the snapshot matrix independently varies every current-authority observation"
    )]
    fn selections_require_current_tenant_connection_snapshots_and_verified_readiness() {
        use crate::{
            connections::ConnectionOperationState as O,
            git_connections::state::{GitConnectionState as C, GitHealthCode as H},
        };
        let version = CredentialVersionId::generate();
        let facts = ProjectPlaneSelectionFacts {
            snapshot_is_current: true,
            removed: false,
            operation_state: O::Succeeded,
            complete: true,
            workspace: "team".into(),
            current_workspace: "team".into(),
            operation_revision: Revision::new(2).unwrap(),
            current_revision: Revision::new(2).unwrap(),
            credential_version: version,
            current_credential_version: version,
        };
        assert!(facts.selectable("team"));
        assert!(
            !ProjectPlaneSelectionFacts {
                snapshot_is_current: false,
                ..facts.clone()
            }
            .selectable("team")
        );
        assert!(!facts.selectable("other"));
        assert!(
            !ProjectPlaneSelectionFacts {
                removed: true,
                ..facts.clone()
            }
            .selectable("team")
        );
        assert!(
            !ProjectPlaneSelectionFacts {
                complete: false,
                ..facts.clone()
            }
            .selectable("team")
        );
        assert!(
            !ProjectPlaneSelectionFacts {
                current_revision: Revision::new(3).unwrap(),
                ..facts.clone()
            }
            .selectable("team")
        );
        assert!(
            !ProjectPlaneSelectionFacts {
                current_credential_version: CredentialVersionId::generate(),
                ..facts.clone()
            }
            .selectable("team")
        );
        for state in [O::Pending, O::Running, O::Failed, O::Canceled] {
            assert!(
                !ProjectPlaneSelectionFacts {
                    operation_state: state,
                    ..facts.clone()
                }
                .selectable("team")
            );
        }
        let git = ProjectGitSelectionFacts {
            state: C::Active,
            health: H::Ready,
            invalidated: false,
            archived: false,
            disabled: false,
        };
        assert!(git.ready());
        for state in [C::Pending, C::Invalid, C::Removed] {
            assert!(!ProjectGitSelectionFacts { state, ..git }.selectable());
        }
        assert!(
            !ProjectGitSelectionFacts {
                invalidated: true,
                ..git
            }
            .selectable()
        );
        for health in [
            H::Unchecked,
            H::PermissionMissing,
            H::Empty,
            H::Denied,
            H::Missing,
            H::RateLimited,
            H::Unavailable,
            H::InvalidResponse,
        ] {
            assert!(!ProjectGitSelectionFacts { health, ..git }.ready());
        }
        for health in [H::Removed, H::VerificationRequired, H::Forbidden] {
            assert!(!ProjectGitSelectionFacts { health, ..git }.selectable());
        }
        assert!(
            !ProjectGitSelectionFacts {
                archived: true,
                ..git
            }
            .ready()
        );
        assert!(
            !ProjectGitSelectionFacts {
                disabled: true,
                ..git
            }
            .ready()
        );
    }
    #[test]
    fn missing_milestone_prerequisites_always_block_enablement() {
        for mapped in [false, true] {
            for plane in [false, true] {
                for git in [false, true] {
                    let blockers = project_readiness(mapped, plane, git);
                    for blocker in [
                        ProjectReadinessBlocker::SettingsValidationPending,
                        ProjectReadinessBlocker::PlaneSetupPending,
                        ProjectReadinessBlocker::CodexCredentialPending,
                        ProjectReadinessBlocker::MachineSelectionPending,
                        ProjectReadinessBlocker::SecretValidationPending,
                    ] {
                        assert!(blockers.contains(&blocker));
                    }
                    assert_eq!(
                        blockers.contains(&ProjectReadinessBlocker::ProviderMappingsMissing),
                        !mapped
                    );
                }
            }
        }
    }
    #[test]
    fn current_management_permission_matrix() {
        for owner in [false, true] {
            for role in [
                None,
                Some(linex_domain::ProjectRole::Viewer),
                Some(linex_domain::ProjectRole::Developer),
                Some(linex_domain::ProjectRole::Operator),
            ] {
                for owner_only in [false, true] {
                    assert_eq!(
                        require_project_manager(owner, role, owner_only).is_ok(),
                        owner || (!owner_only && role == Some(linex_domain::ProjectRole::Operator))
                    );
                }
            }
        }
    }
    #[test]
    fn suspended_organization_administration_cannot_enable_work() {
        assert_eq!(
            require_project_enable_authority(false, ProjectTransition::Enable),
            Err(ProjectFailure::Tenancy(
                TenancyFailure::OrganizationSuspended
            ))
        );
        assert!(require_project_enable_authority(true, ProjectTransition::Enable).is_ok());
        for transition in [
            ProjectTransition::Disable,
            ProjectTransition::Delete,
            ProjectTransition::Restore,
        ] {
            assert!(require_project_enable_authority(false, transition).is_ok());
        }
    }
    #[test]
    fn lifecycle_barriers_preserve_cancellation_and_revocation_after_restore() {
        let barrier = ProjectLifecycleBarrier {
            revision: Revision::new(5).unwrap(),
            grant_generation: Revision::new(2).unwrap(),
            cancellation: ProjectCancellation::All,
            recorded_at: UtcTimestamp::from_unix_timestamp_micros(0).unwrap(),
        };
        for queued in [false, true] {
            assert!(barrier.cancels(Revision::new(4).unwrap(), queued));
            assert!(!barrier.cancels(Revision::new(6).unwrap(), queued));
        }
        assert!(!barrier.grant_is_current(Revision::new(1).unwrap()));
        assert!(barrier.grant_is_current(Revision::new(2).unwrap()));
        let disabled = ProjectLifecycleBarrier {
            cancellation: ProjectCancellation::Queued,
            ..barrier
        };
        assert!(!disabled.cancels(Revision::new(4).unwrap(), false));
        assert!(disabled.cancels(Revision::new(4).unwrap(), true));
        for count in [1, 2, 100] {
            assert!(
                linex_domain::guard_project_remap(
                    ProjectLifecycle::Disabled,
                    true,
                    ProjectWorkInterlock::NonterminalTasks(count).nonterminal_count()
                )
                .is_err()
            );
        }
    }
    #[test]
    fn shared_repository_requires_unique_persisted_work_identity() {
        let connection = ProviderConnectionId::generate();
        let a = PersistedProjectGitRoute {
            project_id: ProjectId::generate(),
            task_id: TaskId::generate(),
            connection_id: connection,
            repository_id: 42,
            branch: "linex/a".into(),
            pull_request_number: Some(3),
        };
        let b = PersistedProjectGitRoute {
            project_id: ProjectId::generate(),
            task_id: TaskId::generate(),
            branch: "linex/b".into(),
            pull_request_number: Some(4),
            ..a.clone()
        };
        let routes = [a.clone(), b.clone()];
        assert!(
            resolve_project_git_route(&routes, connection, 42, ProjectGitIdentity::RepositoryOnly)
                .is_err()
        );
        assert_eq!(
            resolve_project_git_route(
                &routes,
                connection,
                42,
                ProjectGitIdentity::Branch("linex/a")
            )
            .unwrap()
            .project_id,
            a.project_id
        );
        assert_eq!(
            resolve_project_git_route(&routes, connection, 42, ProjectGitIdentity::PullRequest(4))
                .unwrap()
                .project_id,
            b.project_id
        );
        assert_eq!(
            resolve_project_git_route(&routes, connection, 42, ProjectGitIdentity::Task(a.task_id))
                .unwrap()
                .project_id,
            a.project_id
        );
        assert!(
            resolve_project_git_route(
                &routes,
                ProviderConnectionId::generate(),
                42,
                ProjectGitIdentity::Task(a.task_id)
            )
            .is_err()
        );
        assert!(
            resolve_project_git_route(
                &[a.clone(), a],
                connection,
                42,
                ProjectGitIdentity::PullRequest(3)
            )
            .is_err()
        );
    }
}
