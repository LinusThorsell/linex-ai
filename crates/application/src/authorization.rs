//! Capability-specific authorization proofs and policy evaluation.

use core::marker::PhantomData;

use linex_domain::{
    Actor, CapabilityCode, CorrelationId, MembershipId, OrganizationId, OrganizationRole,
    OrganizationState, ProjectId, ProjectRole, ProjectRoleAssignmentId, Revision, UserId,
    UserState, UtcTimestamp,
};

use crate::{
    AuthenticatedUserContext, PlatformAdminContext, PlatformProjectAuthorizationRepository,
    ProjectAuthorizationRepository, TenancyFailure, TenantContext,
};

mod sealed {
    pub trait Sealed {}
}

/// A sealed semantic capability. Values cannot be implemented by callers.
pub trait Capability: sealed::Sealed + Copy + Send + Sync + 'static {
    const CODE: CapabilityCode;
}

macro_rules! capabilities {
    ($($name:ident => $code:ident),+ $(,)?) => {$($crate::authorization::capability!($name, $code);)+};
}

macro_rules! capability {
    ($name:ident, $code:ident) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub struct $name;
        impl sealed::Sealed for $name {}
        impl Capability for $name {
            const CODE: CapabilityCode = CapabilityCode::$code;
        }
    };
}
pub(crate) use capability;

capabilities!(
    AccessTenantForAdministration => AccessTenantForAdministration,
    CreateOrganization => CreateOrganization,
    SuspendOrganization => SuspendOrganization,
    ReactivateOrganization => ReactivateOrganization,
    DeleteOrganization => DeleteOrganization,
    AssignFirstOwner => AssignFirstOwner,
    ManagePlatformSettings => ManagePlatformSettings,
    ViewOrganization => ViewOrganization,
    ViewOrganizationMembers => ViewOrganizationMembers,
    ManageOrganizationMembers => ManageOrganizationMembers,
    CreateProject => CreateProject,
    DeleteProject => DeleteProject,
    ListProjectRoleAssignments => ListProjectRoleAssignments,
    ManageProjectRoleAssignments => ManageProjectRoleAssignments,
    ManageOrganizationConnections => ManageOrganizationConnections,
    ManageOrganizationCredentials => ManageOrganizationCredentials,
    ManageOrganizationSecretValues => ManageOrganizationSecretValues,
    ViewOrganizationAudit => ViewOrganizationAudit,
    ExportOrganizationData => ExportOrganizationData,
    ConfigureProjectSettings => ConfigureProjectSettings,
    ConfigureProjectWebhookSecret => ConfigureProjectWebhookSecret,
    ViewProjectCredentialHealth => ViewProjectCredentialHealth,
    AttachProjectSecret => AttachProjectSecret,
    ViewSecretMetadata => ViewSecretMetadata,
    ViewProjectOperationalStatus => ViewProjectOperationalStatus,
    ViewProjectSourceContent => ViewProjectSourceContent,
    ViewTaskLogs => ViewTaskLogs,
    ViewTaskEvidence => ViewTaskEvidence,
    ViewTaskAttachments => ViewTaskAttachments,
    ViewAgentPromptOutput => ViewAgentPromptOutput,
    ViewValidationOutput => ViewValidationOutput,
    MintArtifactDownloadUrl => MintArtifactDownloadUrl,
    StartTask => StartTask,
    CancelTask => CancelTask,
    RetryTask => RetryTask,
    RestartTask => RestartTask,
    SteerTask => SteerTask,
    RequestMerge => RequestMerge,
);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthorizationScope {
    Organization(OrganizationId),
    Project {
        organization_id: OrganizationId,
        project_id: ProjectId,
    },
}

impl AuthorizationScope {
    #[must_use]
    pub const fn organization_id(self) -> OrganizationId {
        match self {
            Self::Organization(id)
            | Self::Project {
                organization_id: id,
                ..
            } => id,
        }
    }

    #[must_use]
    pub const fn project_id(self) -> Option<ProjectId> {
        match self {
            Self::Organization(_) => None,
            Self::Project { project_id, .. } => Some(project_id),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthorizationBasis {
    PlatformAdministrator,
    OrganizationOwner {
        membership_id: MembershipId,
        membership_revision: Revision,
    },
    ProjectRoleAssignment {
        membership_id: MembershipId,
        membership_revision: Revision,
        assignment_id: ProjectRoleAssignmentId,
        assignment_revision: Revision,
        role: ProjectRole,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuthorityRevision {
    pub user_revision: Revision,
    pub organization_generation: Revision,
}

/// Opaque current database facts for an ordinary user's access to one project.
///
/// Persistence adapters can populate this value only through the factory that
/// an application authorization operation lends to a repository call. A
/// transport cannot manufacture current authority or supply a role directly:
///
/// ```compile_fail,E0451
/// use linex_application::ProjectAuthorityFacts;
///
/// fn copy_as_forged(facts: ProjectAuthorityFacts) -> ProjectAuthorityFacts {
///     ProjectAuthorityFacts { ..facts }
/// }
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectAuthorityFacts {
    actor_user_id: UserId,
    user_state: UserState,
    user_revision: Revision,
    organization_id: OrganizationId,
    organization_state: OrganizationState,
    organization_generation: Revision,
    membership_id: MembershipId,
    membership_role: OrganizationRole,
    membership_revision: Revision,
    project_id: ProjectId,
    assignment: Option<ProjectAssignmentFacts>,
    checked_at: UtcTimestamp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ProjectAssignmentFacts {
    id: ProjectRoleAssignmentId,
    role: ProjectRole,
    revision: Revision,
}

/// Opaque current project facts for an already-authorized scoped administrator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdminProjectAuthorityFacts {
    administrator_user_id: UserId,
    user_state: UserState,
    user_revision: Revision,
    organization_id: OrganizationId,
    organization_state: OrganizationState,
    organization_generation: Revision,
    project_id: ProjectId,
    checked_at: UtcTimestamp,
}

/// A short-lived construction capability lent only while a repository reloads
/// current authority for an application authorization operation.
///
/// The constructor is private. This type exists because Rust crate privacy has
/// no friend-crate mechanism: the application owns evaluation while the
/// persistence adapter owns database decoding.
///
/// A caller outside the application operation cannot create the capability and
/// use it to supply a role:
///
/// ```compile_fail,E0451
/// use linex_application::ProjectAuthorityFactsFactory;
/// use linex_domain::ProjectRole;
///
/// let factory = ProjectAuthorityFactsFactory { _private: () };
/// let _selected_role = ProjectRole::Operator;
/// let _ = factory;
/// ```
#[doc(hidden)]
pub struct ProjectAuthorityFactsFactory {
    _private: (),
}

impl ProjectAuthorityFactsFactory {
    pub(crate) const fn new() -> Self {
        Self { _private: () }
    }

    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn project(
        &self,
        actor_user_id: UserId,
        user_state: UserState,
        user_revision: Revision,
        organization_id: OrganizationId,
        organization_state: OrganizationState,
        organization_generation: Revision,
        membership_id: MembershipId,
        membership_role: OrganizationRole,
        membership_revision: Revision,
        project_id: ProjectId,
        assignment: Option<(ProjectRoleAssignmentId, ProjectRole, Revision)>,
        checked_at: UtcTimestamp,
    ) -> ProjectAuthorityFacts {
        ProjectAuthorityFacts {
            actor_user_id,
            user_state,
            user_revision,
            organization_id,
            organization_state,
            organization_generation,
            membership_id,
            membership_role,
            membership_revision,
            project_id,
            assignment: assignment.map(|(id, role, revision)| ProjectAssignmentFacts {
                id,
                role,
                revision,
            }),
            checked_at,
        }
    }

    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn administrator(
        &self,
        administrator_user_id: UserId,
        user_state: UserState,
        user_revision: Revision,
        organization_id: OrganizationId,
        organization_state: OrganizationState,
        organization_generation: Revision,
        project_id: ProjectId,
        checked_at: UtcTimestamp,
    ) -> AdminProjectAuthorityFacts {
        AdminProjectAuthorityFacts {
            administrator_user_id,
            user_state,
            user_revision,
            organization_id,
            organization_state,
            organization_generation,
            project_id,
            checked_at,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CapabilityScopeKind {
    Platform,
    Organization,
    Project,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CapabilityTier {
    PlatformAdministrator,
    OrganizationMember,
    OrganizationOwner,
    Viewer,
    Developer,
    Operator,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CapabilityPolicy {
    pub scope: CapabilityScopeKind,
    pub minimum_tier: CapabilityTier,
}

/// Returns the single authoritative role policy for every v1 capability.
///
/// This metadata is not an authorization result. Callers must still obtain a
/// capability-specific [`AuthorizationGrant`] from a current authority check.
#[must_use]
pub const fn capability_policy(code: CapabilityCode) -> CapabilityPolicy {
    use CapabilityCode as Code;
    use CapabilityScopeKind as Scope;
    use CapabilityTier as Tier;

    match code {
        Code::AccessTenantForAdministration
        | Code::CreateOrganization
        | Code::SuspendOrganization
        | Code::ReactivateOrganization
        | Code::DeleteOrganization
        | Code::AssignFirstOwner
        | Code::ManagePlatformSettings => CapabilityPolicy {
            scope: Scope::Platform,
            minimum_tier: Tier::PlatformAdministrator,
        },
        Code::ViewOrganization | Code::ViewOrganizationMembers => CapabilityPolicy {
            scope: Scope::Organization,
            minimum_tier: Tier::OrganizationMember,
        },
        Code::ManageOrganizationMembers
        | Code::CreateProject
        | Code::ManageOrganizationConnections
        | Code::ManageOrganizationCredentials
        | Code::ManageOrganizationSecretValues
        | Code::ViewOrganizationAudit
        | Code::ExportOrganizationData => CapabilityPolicy {
            scope: Scope::Organization,
            minimum_tier: Tier::OrganizationOwner,
        },
        Code::DeleteProject
        | Code::ListProjectRoleAssignments
        | Code::ManageProjectRoleAssignments => CapabilityPolicy {
            scope: Scope::Project,
            minimum_tier: Tier::OrganizationOwner,
        },
        Code::ConfigureProjectSettings
        | Code::ConfigureProjectWebhookSecret
        | Code::ViewProjectCredentialHealth
        | Code::AttachProjectSecret => CapabilityPolicy {
            scope: Scope::Project,
            minimum_tier: Tier::Operator,
        },
        Code::ViewSecretMetadata
        | Code::ViewProjectSourceContent
        | Code::ViewTaskLogs
        | Code::ViewTaskEvidence
        | Code::ViewTaskAttachments
        | Code::ViewAgentPromptOutput
        | Code::ViewValidationOutput
        | Code::MintArtifactDownloadUrl
        | Code::StartTask
        | Code::CancelTask
        | Code::RetryTask
        | Code::RestartTask
        | Code::SteerTask
        | Code::RequestMerge => CapabilityPolicy {
            scope: Scope::Project,
            minimum_tier: Tier::Developer,
        },
        Code::ViewProjectOperationalStatus => CapabilityPolicy {
            scope: Scope::Project,
            minimum_tier: Tier::Viewer,
        },
    }
}

/// Capability that can be evaluated for one existing project.
pub trait ProjectCapability: Capability {
    const ADMIN_RECOVERY_WHILE_SUSPENDED: bool = false;
}

macro_rules! project_capabilities {
    ($($capability:ty),+ $(,)?) => {$(impl ProjectCapability for $capability {})+};
}

project_capabilities!(DeleteProject);
project_capabilities!(
    ConfigureProjectSettings,
    ConfigureProjectWebhookSecret,
    ViewProjectCredentialHealth,
    AttachProjectSecret
);
project_capabilities!(
    ViewSecretMetadata,
    ViewProjectSourceContent,
    ViewTaskLogs,
    ViewTaskEvidence,
    ViewTaskAttachments,
    ViewAgentPromptOutput,
    ViewValidationOutput,
    MintArtifactDownloadUrl,
    StartTask,
    CancelTask,
    RetryTask,
    RestartTask,
    SteerTask,
    RequestMerge
);
project_capabilities!(ViewProjectOperationalStatus);

impl ProjectCapability for ListProjectRoleAssignments {
    const ADMIN_RECOVERY_WHILE_SUSPENDED: bool = true;
}

impl ProjectCapability for ManageProjectRoleAssignments {
    const ADMIN_RECOVERY_WHILE_SUSPENDED: bool = true;
}

/// Non-forgeable proof for exactly one capability and scope.
///
/// Transports cannot construct a grant directly:
///
/// ```compile_fail,E0451
/// use core::marker::PhantomData;
/// use linex_application::{AuthorizationBasis, AuthorizationGrant, AuthorizationScope,
///     AuthorityRevision, ViewProjectOperationalStatus};
/// use linex_domain::{CorrelationId, OrganizationId, ProjectId, Revision, UserId,
///     UtcTimestamp};
///
/// let grant = AuthorizationGrant::<ViewProjectOperationalStatus> {
///     actor_user_id: UserId::generate(),
///     scope: AuthorizationScope::Project {
///         organization_id: OrganizationId::generate(),
///         project_id: ProjectId::generate(),
///     },
///     basis: AuthorizationBasis::PlatformAdministrator,
///     correlation_id: CorrelationId::generate(),
///     authority_revision: AuthorityRevision {
///         user_revision: Revision::new(1).unwrap(),
///         organization_generation: Revision::new(1).unwrap(),
///     },
///     accepted_at: UtcTimestamp::from_unix_timestamp_micros(1).unwrap(),
///     marker: PhantomData,
/// };
/// ```
///
/// A grant for one capability cannot be passed to an operation requiring
/// another capability:
///
/// ```compile_fail,E0308
/// use linex_application::{AuthorizationGrant, RequestMerge,
///     ViewProjectOperationalStatus};
/// fn merge(_: AuthorizationGrant<RequestMerge>) {}
/// fn wrong(grant: AuthorizationGrant<ViewProjectOperationalStatus>) { merge(grant); }
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuthorizationGrant<C: Capability> {
    actor_user_id: UserId,
    scope: AuthorizationScope,
    basis: AuthorizationBasis,
    correlation_id: CorrelationId,
    authority_revision: AuthorityRevision,
    accepted_at: UtcTimestamp,
    marker: PhantomData<C>,
}

impl<C: Capability> AuthorizationGrant<C> {
    #[must_use]
    pub const fn actor_user_id(self) -> UserId {
        self.actor_user_id
    }
    #[must_use]
    pub const fn scope(self) -> AuthorizationScope {
        self.scope
    }
    #[must_use]
    pub const fn basis(self) -> AuthorizationBasis {
        self.basis
    }
    #[must_use]
    pub const fn correlation_id(self) -> CorrelationId {
        self.correlation_id
    }
    #[must_use]
    pub const fn authority_revision(self) -> AuthorityRevision {
        self.authority_revision
    }
    #[must_use]
    pub const fn accepted_at(self) -> UtcTimestamp {
        self.accepted_at
    }
    #[must_use]
    pub const fn capability(self) -> CapabilityCode {
        C::CODE
    }

    #[must_use]
    pub const fn platform_context(self) -> Option<PlatformAdminContext> {
        match self.basis {
            AuthorizationBasis::PlatformAdministrator => Some(PlatformAdminContext::new(
                self.actor_user_id,
                crate::PlatformScope::Organization(self.scope.organization_id()),
                self.correlation_id,
            )),
            AuthorizationBasis::OrganizationOwner { .. }
            | AuthorizationBasis::ProjectRoleAssignment { .. } => None,
        }
    }

    #[must_use]
    pub const fn tenant_context(self) -> TenantContext {
        TenantContext::new(
            self.scope.organization_id(),
            Actor::User(self.actor_user_id),
            self.correlation_id,
        )
    }
}

fn grant<C: Capability>(
    actor_user_id: UserId,
    scope: AuthorizationScope,
    basis: AuthorizationBasis,
    correlation_id: CorrelationId,
    authority_revision: AuthorityRevision,
    accepted_at: UtcTimestamp,
) -> AuthorizationGrant<C> {
    AuthorizationGrant {
        actor_user_id,
        scope,
        basis,
        correlation_id,
        authority_revision,
        accepted_at,
        marker: PhantomData,
    }
}

/// Evaluate an already loaded project role against the application's capability tier.
#[must_use]
pub const fn role_satisfies(role: ProjectRole, minimum: CapabilityTier) -> bool {
    match minimum {
        CapabilityTier::Viewer => role.includes(ProjectRole::Viewer),
        CapabilityTier::Developer => role.includes(ProjectRole::Developer),
        CapabilityTier::Operator => role.includes(ProjectRole::Operator),
        CapabilityTier::PlatformAdministrator
        | CapabilityTier::OrganizationMember
        | CapabilityTier::OrganizationOwner => false,
    }
}

pub(crate) fn evaluate_loaded_project<C: ProjectCapability>(
    facts: ProjectAuthorityFacts,
    correlation_id: CorrelationId,
) -> Result<AuthorizationGrant<C>, TenancyFailure> {
    if facts.user_state == UserState::Suspended {
        return Err(TenancyFailure::Forbidden);
    }
    if facts.organization_state == OrganizationState::Suspended {
        return Err(TenancyFailure::OrganizationSuspended);
    }
    let basis = if facts.membership_role == OrganizationRole::Owner {
        if capability_policy(C::CODE).minimum_tier == CapabilityTier::PlatformAdministrator {
            return Err(TenancyFailure::Forbidden);
        }
        AuthorizationBasis::OrganizationOwner {
            membership_id: facts.membership_id,
            membership_revision: facts.membership_revision,
        }
    } else {
        let assignment = facts.assignment.ok_or(TenancyFailure::NotFound)?;
        let policy = capability_policy(C::CODE);
        if policy.scope != CapabilityScopeKind::Project
            || !role_satisfies(assignment.role, policy.minimum_tier)
        {
            return Err(TenancyFailure::Forbidden);
        }
        AuthorizationBasis::ProjectRoleAssignment {
            membership_id: facts.membership_id,
            membership_revision: facts.membership_revision,
            assignment_id: assignment.id,
            assignment_revision: assignment.revision,
            role: assignment.role,
        }
    };
    Ok(grant(
        facts.actor_user_id,
        AuthorizationScope::Project {
            organization_id: facts.organization_id,
            project_id: facts.project_id,
        },
        basis,
        correlation_id,
        AuthorityRevision {
            user_revision: facts.user_revision,
            organization_generation: facts.organization_generation,
        },
        facts.checked_at,
    ))
}

pub(crate) fn evaluate_project_as_admin<C: ProjectCapability>(
    admin: PlatformAdminContext,
    facts: AdminProjectAuthorityFacts,
) -> Result<AuthorizationGrant<C>, TenancyFailure> {
    if admin.administrator_id() != facts.administrator_user_id
        || admin.scope() != crate::PlatformScope::Organization(facts.organization_id)
    {
        return Err(TenancyFailure::Forbidden);
    }
    if facts.user_state == UserState::Suspended {
        return Err(TenancyFailure::Forbidden);
    }
    if facts.organization_state == OrganizationState::Suspended
        && !C::ADMIN_RECOVERY_WHILE_SUSPENDED
    {
        return Err(TenancyFailure::OrganizationSuspended);
    }
    Ok(grant(
        facts.administrator_user_id,
        AuthorizationScope::Project {
            organization_id: facts.organization_id,
            project_id: facts.project_id,
        },
        AuthorizationBasis::PlatformAdministrator,
        admin.correlation_id(),
        AuthorityRevision {
            user_revision: facts.user_revision,
            organization_generation: facts.organization_generation,
        },
        facts.checked_at,
    ))
}

/// Loads and evaluates an ordinary user's current database authority for one
/// project capability.
///
/// Callers supply only authenticated identity and resource scope; roles and
/// revisions come from the repository inside this application operation.
///
/// # Errors
///
/// Returns a fail-closed tenancy failure when the repository cannot load
/// current facts or policy denies the exact capability and project scope.
///
/// The raw fact evaluator is intentionally not part of the public API:
///
/// ```compile_fail,E0603
/// use linex_application::authorization::evaluate_project;
/// ```
pub async fn authorize_project<C: ProjectCapability>(
    repository: &(impl ProjectAuthorizationRepository + ?Sized),
    authenticated: AuthenticatedUserContext,
    project_id: ProjectId,
) -> Result<AuthorizationGrant<C>, TenancyFailure> {
    let factory = ProjectAuthorityFactsFactory::new();
    let facts = repository
        .project_authority(authenticated, project_id, &factory)
        .await?;
    evaluate_loaded_project::<C>(facts, authenticated.correlation_id())
}

/// Reloads and evaluates a scoped Platform Administrator's current database
/// authority for one project capability.
///
/// # Errors
///
/// Returns a fail-closed tenancy failure when current database facts or the
/// scoped administrator policy deny the capability.
pub async fn authorize_project_as_admin<C: ProjectCapability>(
    repository: &(impl PlatformProjectAuthorizationRepository + ?Sized),
    admin: PlatformAdminContext,
    project_id: ProjectId,
) -> Result<AuthorizationGrant<C>, TenancyFailure> {
    let factory = ProjectAuthorityFactsFactory::new();
    let facts = repository
        .admin_project_authority(admin, project_id, &factory)
        .await?;
    evaluate_project_as_admin::<C>(admin, facts)
}

/// Capabilities whose delayed effects require a distinct current recheck proof.
pub trait HighImpactCapability: Capability {}
impl HighImpactCapability for DeleteOrganization {}
impl HighImpactCapability for DeleteProject {}
impl HighImpactCapability for ManageOrganizationSecretValues {}
impl HighImpactCapability for RequestMerge {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AcceptedAuthorization<C: HighImpactCapability>(AuthorizationGrant<C>);

impl<C: HighImpactCapability> AcceptedAuthorization<C> {
    #[must_use]
    pub const fn from_grant(grant: AuthorizationGrant<C>) -> Self {
        Self(grant)
    }
    #[must_use]
    pub const fn actor_user_id(self) -> UserId {
        self.0.actor_user_id
    }
    #[must_use]
    pub const fn capability(self) -> CapabilityCode {
        C::CODE
    }
    #[must_use]
    pub const fn scope(self) -> AuthorizationScope {
        self.0.scope
    }
    #[must_use]
    pub const fn basis(self) -> AuthorizationBasis {
        self.0.basis
    }
    #[must_use]
    pub const fn correlation_id(self) -> CorrelationId {
        self.0.correlation_id
    }
    #[must_use]
    pub const fn authority_revision(self) -> AuthorityRevision {
        self.0.authority_revision
    }
    #[must_use]
    pub const fn accepted_at(self) -> UtcTimestamp {
        self.0.accepted_at
    }
}

/// A fresh proof accepted by a delayed high-impact effect.
///
/// Historical acceptance evidence cannot be passed directly to an effect:
///
/// ```compile_fail,E0308
/// use linex_application::{AcceptedAuthorization, RecheckedAuthorization, RequestMerge};
/// fn execute(_: RecheckedAuthorization<RequestMerge>) {}
/// fn delayed(accepted: AcceptedAuthorization<RequestMerge>) { execute(accepted); }
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecheckedAuthorization<C: HighImpactCapability>(AuthorizationGrant<C>);

impl<C: HighImpactCapability> RecheckedAuthorization<C> {
    pub(crate) const fn new(grant: AuthorizationGrant<C>) -> Self {
        Self(grant)
    }
    #[must_use]
    pub const fn grant(self) -> AuthorizationGrant<C> {
        self.0
    }
}

pub(crate) const fn delayed_authorization_failure(error: TenancyFailure) -> TenancyFailure {
    match error {
        TenancyFailure::NotFound | TenancyFailure::OrganizationSuspended => {
            TenancyFailure::Forbidden
        }
        other => other,
    }
}

pub(crate) fn recheck_loaded_project_grant<C: ProjectCapability>(
    accepted: AuthorizationGrant<C>,
    facts: ProjectAuthorityFacts,
) -> Result<AuthorizationGrant<C>, TenancyFailure> {
    let AuthorizationScope::Project {
        organization_id,
        project_id,
    } = accepted.scope()
    else {
        return Err(TenancyFailure::Forbidden);
    };
    if accepted.actor_user_id() != facts.actor_user_id
        || project_id != facts.project_id
        || organization_id != facts.organization_id
    {
        return Err(TenancyFailure::Forbidden);
    }
    evaluate_loaded_project::<C>(facts, accepted.correlation_id())
        .map_err(delayed_authorization_failure)
}

/// Rechecks ordinary project evidence after authoritatively reloading all
/// current facts from the repository at effect-execution time.
///
/// # Errors
///
/// Returns `Forbidden` when accepted authority has disappeared or current
/// policy denies the capability. Initial request authorization retains its
/// non-enumerating `NotFound` behavior.
///
/// Historical facts cannot be supplied in place of the repository reload:
///
/// ```compile_fail,E0277
/// use linex_application::{AcceptedAuthorization, ProjectAuthorityFacts, RequestMerge,
///     recheck_project};
///
/// fn stale(
///     accepted: AcceptedAuthorization<RequestMerge>,
///     request_facts: ProjectAuthorityFacts,
/// ) {
///     let _ = recheck_project(&request_facts, accepted);
/// }
/// ```
pub async fn recheck_project<C: ProjectCapability + HighImpactCapability>(
    repository: &(impl ProjectAuthorizationRepository + ?Sized),
    accepted: AcceptedAuthorization<C>,
) -> Result<RecheckedAuthorization<C>, TenancyFailure> {
    let AuthorizationScope::Project {
        organization_id,
        project_id,
    } = accepted.scope()
    else {
        return Err(TenancyFailure::Forbidden);
    };
    let authenticated = AuthenticatedUserContext::from_authenticated_session(
        accepted.actor_user_id(),
        accepted.correlation_id(),
    );
    let factory = ProjectAuthorityFactsFactory::new();
    let facts = repository
        .recheck_project_authority(authenticated, project_id, &factory)
        .await
        .map_err(delayed_authorization_failure)?;
    recheck_loaded_project(accepted, organization_id, facts)
}

fn recheck_loaded_project<C: ProjectCapability + HighImpactCapability>(
    accepted: AcceptedAuthorization<C>,
    organization_id: OrganizationId,
    facts: ProjectAuthorityFacts,
) -> Result<RecheckedAuthorization<C>, TenancyFailure> {
    if accepted.actor_user_id() != facts.actor_user_id
        || accepted.scope()
            != (AuthorizationScope::Project {
                organization_id,
                project_id: facts.project_id,
            })
        || facts.organization_id != organization_id
    {
        return Err(TenancyFailure::Forbidden);
    }
    evaluate_loaded_project::<C>(facts, accepted.correlation_id())
        .map_err(delayed_authorization_failure)
        .map(RecheckedAuthorization::new)
}

/// Rechecks administrator project evidence after normal authentication and a
/// fresh numeric-ID allowlist decision have produced `admin`.
///
/// # Errors
///
/// Returns a fail-closed tenancy failure when the accepted evidence was not
/// administrator-scoped, the actor/scope differs, or current facts deny the
/// capability.
pub async fn recheck_project_as_admin<C: ProjectCapability + HighImpactCapability>(
    repository: &(impl PlatformProjectAuthorizationRepository + ?Sized),
    accepted: AcceptedAuthorization<C>,
    admin: PlatformAdminContext,
) -> Result<RecheckedAuthorization<C>, TenancyFailure> {
    let AuthorizationScope::Project {
        organization_id,
        project_id,
    } = accepted.scope()
    else {
        return Err(TenancyFailure::Forbidden);
    };
    let factory = ProjectAuthorityFactsFactory::new();
    let facts = repository
        .recheck_admin_project_authority(admin, project_id, &factory)
        .await
        .map_err(delayed_authorization_failure)?;
    recheck_loaded_project_as_admin(accepted, admin, organization_id, facts)
}

fn recheck_loaded_project_as_admin<C: ProjectCapability + HighImpactCapability>(
    accepted: AcceptedAuthorization<C>,
    admin: PlatformAdminContext,
    organization_id: OrganizationId,
    facts: AdminProjectAuthorityFacts,
) -> Result<RecheckedAuthorization<C>, TenancyFailure> {
    if accepted.basis() != AuthorizationBasis::PlatformAdministrator
        || accepted.actor_user_id() != admin.administrator_id()
        || accepted.scope()
            != (AuthorizationScope::Project {
                organization_id,
                project_id: facts.project_id,
            })
        || facts.organization_id != organization_id
    {
        return Err(TenancyFailure::Forbidden);
    }
    evaluate_project_as_admin::<C>(admin, facts)
        .map_err(delayed_authorization_failure)
        .map(RecheckedAuthorization::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug)]
    enum Subject {
        PlatformAdministrator,
        OrganizationOwner,
        Operator,
        Developer,
        Viewer,
        UnassignedMember,
        Outsider,
        SuspendedUser,
        SuspendedOrganization,
    }

    fn expected(subject: Subject, policy: CapabilityPolicy) -> bool {
        use CapabilityScopeKind as Scope;
        use CapabilityTier as Tier;
        use Subject as Who;

        match subject {
            Who::PlatformAdministrator => true,
            Who::OrganizationOwner => policy.minimum_tier != Tier::PlatformAdministrator,
            Who::Operator => {
                policy.minimum_tier == Tier::OrganizationMember
                    || (policy.scope == Scope::Project
                        && matches!(
                            policy.minimum_tier,
                            Tier::Operator | Tier::Developer | Tier::Viewer
                        ))
            }
            Who::Developer => {
                policy.minimum_tier == Tier::OrganizationMember
                    || (policy.scope == Scope::Project
                        && matches!(policy.minimum_tier, Tier::Developer | Tier::Viewer))
            }
            Who::Viewer => {
                policy.minimum_tier == Tier::OrganizationMember
                    || (policy.scope == Scope::Project && policy.minimum_tier == Tier::Viewer)
            }
            Who::UnassignedMember => policy.minimum_tier == Tier::OrganizationMember,
            Who::Outsider | Who::SuspendedUser | Who::SuspendedOrganization => false,
        }
    }

    fn facts(role: OrganizationRole, project_role: Option<ProjectRole>) -> ProjectAuthorityFacts {
        ProjectAuthorityFacts {
            actor_user_id: UserId::generate(),
            user_state: UserState::Active,
            user_revision: Revision::new(1).unwrap(),
            organization_id: OrganizationId::generate(),
            organization_state: OrganizationState::Active,
            organization_generation: Revision::new(1).unwrap(),
            membership_id: MembershipId::generate(),
            membership_role: role,
            membership_revision: Revision::new(1).unwrap(),
            project_id: ProjectId::generate(),
            assignment: project_role.map(|role| ProjectAssignmentFacts {
                id: ProjectRoleAssignmentId::generate(),
                role,
                revision: Revision::new(1).unwrap(),
            }),
            checked_at: UtcTimestamp::from_unix_timestamp_micros(1_700_000_000_000_000).unwrap(),
        }
    }

    fn admin_facts(
        admin: PlatformAdminContext,
        project_id: ProjectId,
    ) -> AdminProjectAuthorityFacts {
        let crate::PlatformScope::Organization(organization_id) = admin.scope() else {
            panic!("test administrator must be organization-scoped");
        };
        AdminProjectAuthorityFacts {
            administrator_user_id: admin.administrator_id(),
            user_state: UserState::Active,
            user_revision: Revision::new(1).unwrap(),
            organization_id,
            organization_state: OrganizationState::Active,
            organization_generation: Revision::new(1).unwrap(),
            project_id,
            checked_at: UtcTimestamp::from_unix_timestamp_micros(1_700_000_000_000_000).unwrap(),
        }
    }

    #[test]
    fn hierarchy_and_owner_policy_are_exhaustive_at_boundaries() {
        let correlation = CorrelationId::generate();
        assert!(
            evaluate_loaded_project::<ViewProjectOperationalStatus>(
                facts(OrganizationRole::Member, Some(ProjectRole::Viewer)),
                correlation
            )
            .is_ok()
        );
        assert!(
            evaluate_loaded_project::<ViewProjectSourceContent>(
                facts(OrganizationRole::Member, Some(ProjectRole::Viewer)),
                correlation
            )
            .is_err()
        );
        assert!(
            evaluate_loaded_project::<ViewProjectSourceContent>(
                facts(OrganizationRole::Member, Some(ProjectRole::Developer)),
                correlation
            )
            .is_ok()
        );
        assert!(
            evaluate_loaded_project::<ConfigureProjectSettings>(
                facts(OrganizationRole::Member, Some(ProjectRole::Developer)),
                correlation
            )
            .is_err()
        );
        assert!(
            evaluate_loaded_project::<ConfigureProjectSettings>(
                facts(OrganizationRole::Member, Some(ProjectRole::Operator)),
                correlation
            )
            .is_ok()
        );
        assert!(
            evaluate_loaded_project::<ManageProjectRoleAssignments>(
                facts(OrganizationRole::Member, Some(ProjectRole::Operator)),
                correlation
            )
            .is_err()
        );
        assert!(
            evaluate_loaded_project::<ManageProjectRoleAssignments>(
                facts(OrganizationRole::Owner, None),
                correlation
            )
            .is_ok()
        );
        assert_eq!(
            evaluate_loaded_project::<ViewProjectOperationalStatus>(
                facts(OrganizationRole::Member, None),
                correlation
            ),
            Err(TenancyFailure::NotFound)
        );
    }

    #[test]
    fn complete_v1_capability_matrix_is_explicit_for_every_subject() {
        let subjects = [
            Subject::PlatformAdministrator,
            Subject::OrganizationOwner,
            Subject::Operator,
            Subject::Developer,
            Subject::Viewer,
            Subject::UnassignedMember,
            Subject::Outsider,
            Subject::SuspendedUser,
            Subject::SuspendedOrganization,
        ];
        let mut rows = 0;
        let mut allowed_by_subject = [0_usize; 9];
        for capability in CapabilityCode::ALL {
            let policy = capability_policy(capability);
            for (subject_index, subject) in subjects.iter().copied().enumerate() {
                let allowed = expected(subject, policy);
                allowed_by_subject[subject_index] += usize::from(allowed);
                match subject {
                    Subject::PlatformAdministrator => assert!(allowed),
                    Subject::OrganizationOwner => assert_eq!(
                        allowed,
                        policy.minimum_tier != CapabilityTier::PlatformAdministrator
                    ),
                    Subject::Outsider | Subject::SuspendedUser | Subject::SuspendedOrganization => {
                        assert!(!allowed);
                    }
                    Subject::Operator
                    | Subject::Developer
                    | Subject::Viewer
                    | Subject::UnassignedMember => {}
                }
                rows += 1;
            }
        }
        assert_eq!(rows, CapabilityCode::ALL.len() * subjects.len());
        assert_eq!(
            allowed_by_subject,
            [38, 31, 21, 17, 3, 2, 0, 0, 0],
            "the complete v1 capability vocabulary changed without updating the subject matrix"
        );

        assert_eq!(
            capability_policy(CapabilityCode::ViewProjectOperationalStatus),
            CapabilityPolicy {
                scope: CapabilityScopeKind::Project,
                minimum_tier: CapabilityTier::Viewer,
            }
        );
        for source_bearing in [
            CapabilityCode::ViewProjectSourceContent,
            CapabilityCode::ViewTaskLogs,
            CapabilityCode::ViewTaskEvidence,
            CapabilityCode::ViewTaskAttachments,
            CapabilityCode::ViewAgentPromptOutput,
            CapabilityCode::ViewValidationOutput,
            CapabilityCode::MintArtifactDownloadUrl,
        ] {
            assert_eq!(
                capability_policy(source_bearing).minimum_tier,
                CapabilityTier::Developer
            );
        }
    }

    fn assert_project_matrix<C: ProjectCapability>() {
        let correlation = CorrelationId::generate();
        assert!(
            evaluate_loaded_project::<C>(facts(OrganizationRole::Owner, None), correlation).is_ok()
        );
        let policy = capability_policy(C::CODE);
        for role in [
            ProjectRole::Operator,
            ProjectRole::Developer,
            ProjectRole::Viewer,
        ] {
            assert_eq!(
                evaluate_loaded_project::<C>(
                    facts(OrganizationRole::Member, Some(role)),
                    correlation
                )
                .is_ok(),
                role_satisfies(role, policy.minimum_tier),
                "{} disagrees for {}",
                C::CODE.as_str(),
                role.as_str()
            );
        }
    }

    #[test]
    fn every_project_capability_uses_the_declared_matrix() {
        macro_rules! check {
            ($($capability:ty),+ $(,)?) => {$(assert_project_matrix::<$capability>();)+};
        }
        check!(
            DeleteProject,
            ListProjectRoleAssignments,
            ManageProjectRoleAssignments,
            ConfigureProjectSettings,
            ConfigureProjectWebhookSecret,
            ViewProjectCredentialHealth,
            AttachProjectSecret,
            ViewSecretMetadata,
            ViewProjectOperationalStatus,
            ViewProjectSourceContent,
            ViewTaskLogs,
            ViewTaskEvidence,
            ViewTaskAttachments,
            ViewAgentPromptOutput,
            ViewValidationOutput,
            MintArtifactDownloadUrl,
            StartTask,
            CancelTask,
            RetryTask,
            RestartTask,
            SteerTask,
            RequestMerge,
        );
    }

    #[test]
    fn suspended_actor_and_organization_fail_before_role_evaluation() {
        let correlation = CorrelationId::generate();
        let mut suspended_user = facts(OrganizationRole::Owner, None);
        suspended_user.user_state = UserState::Suspended;
        assert_eq!(
            evaluate_loaded_project::<ViewProjectOperationalStatus>(suspended_user, correlation),
            Err(TenancyFailure::Forbidden)
        );

        let mut suspended_organization = facts(OrganizationRole::Owner, None);
        suspended_organization.organization_state = OrganizationState::Suspended;
        assert_eq!(
            evaluate_loaded_project::<ViewProjectOperationalStatus>(
                suspended_organization,
                correlation
            ),
            Err(TenancyFailure::OrganizationSuspended)
        );
    }

    #[test]
    fn accepted_authorization_cannot_survive_revocation_or_cross_scope() {
        let correlation = CorrelationId::generate();
        let original = facts(OrganizationRole::Member, Some(ProjectRole::Developer));
        let accepted = AcceptedAuthorization::from_grant(
            evaluate_loaded_project::<RequestMerge>(original, correlation).unwrap(),
        );
        let mut revoked = original;
        revoked.assignment = None;
        revoked.organization_generation = Revision::new(2).unwrap();
        assert_eq!(
            recheck_loaded_project(accepted, original.organization_id, revoked),
            Err(TenancyFailure::Forbidden)
        );

        let mut suspended_organization = original;
        suspended_organization.organization_state = OrganizationState::Suspended;
        assert_eq!(
            recheck_loaded_project(accepted, original.organization_id, suspended_organization,),
            Err(TenancyFailure::Forbidden)
        );

        let accepted = AcceptedAuthorization::from_grant(
            evaluate_loaded_project::<RequestMerge>(original, correlation).unwrap(),
        );
        let mut other = original;
        other.project_id = ProjectId::generate();
        assert_eq!(
            recheck_loaded_project(accepted, original.organization_id, other),
            Err(TenancyFailure::Forbidden)
        );

        let accepted = AcceptedAuthorization::from_grant(
            evaluate_loaded_project::<RequestMerge>(original, correlation).unwrap(),
        );
        let mut other_actor = original;
        other_actor.actor_user_id = UserId::generate();
        assert_eq!(
            recheck_loaded_project(accepted, original.organization_id, other_actor),
            Err(TenancyFailure::Forbidden)
        );
    }

    #[derive(Default)]
    struct FakeDelayedMergeEffect {
        executions: usize,
        audited_forbidden: usize,
    }

    impl FakeDelayedMergeEffect {
        fn consume(
            &mut self,
            authorization: Result<RecheckedAuthorization<RequestMerge>, TenancyFailure>,
        ) {
            match authorization {
                Ok(_) => self.executions += 1,
                Err(TenancyFailure::Forbidden) => self.audited_forbidden += 1,
                Err(error) => panic!("unexpected delayed authorization outcome: {error:?}"),
            }
        }
    }

    #[test]
    fn delayed_effect_requires_fresh_rechecked_authority_before_execution() {
        let correlation = CorrelationId::generate();
        let original = facts(OrganizationRole::Member, Some(ProjectRole::Developer));
        let accepted = AcceptedAuthorization::from_grant(
            evaluate_loaded_project::<RequestMerge>(original, correlation).unwrap(),
        );
        let mut effect = FakeDelayedMergeEffect::default();

        let mut revoked = original;
        revoked.assignment = None;
        revoked.organization_generation = Revision::new(2).unwrap();
        effect.consume(recheck_loaded_project(
            accepted,
            original.organization_id,
            revoked,
        ));
        assert_eq!(effect.executions, 0);
        assert_eq!(effect.audited_forbidden, 1);

        effect.consume(recheck_loaded_project(
            accepted,
            original.organization_id,
            original,
        ));
        assert_eq!(effect.executions, 1);
        assert_eq!(effect.audited_forbidden, 1);
    }

    #[test]
    fn delayed_administrator_effect_requires_fresh_scoped_admin_authority() {
        let administrator_id = UserId::generate();
        let organization_id = OrganizationId::generate();
        let project_id = ProjectId::generate();
        let correlation = CorrelationId::generate();
        let admin = PlatformAdminContext::new(
            administrator_id,
            crate::PlatformScope::Organization(organization_id),
            correlation,
        );
        let current = admin_facts(admin, project_id);
        let accepted = AcceptedAuthorization::from_grant(
            evaluate_project_as_admin::<DeleteProject>(admin, current).unwrap(),
        );

        assert!(recheck_loaded_project_as_admin(accepted, admin, organization_id, current).is_ok());

        let wrong_scope = PlatformAdminContext::new(
            administrator_id,
            crate::PlatformScope::Organization(OrganizationId::generate()),
            correlation,
        );
        assert_eq!(
            recheck_loaded_project_as_admin(accepted, wrong_scope, organization_id, current),
            Err(TenancyFailure::Forbidden)
        );
    }
}
