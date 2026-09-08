//! Application-layer foundations for the Linex modular monolith.

pub mod authorization;
pub mod context;
pub mod error;
pub mod identity;
pub mod ports;
pub mod projections;
pub mod resource_access;
pub mod tenancy;
pub mod tenant_job;

pub use authorization::*;
pub use context::{
    AuthenticatedUserContext, MembershipAuthorization, OrganizationMemberContext,
    OrganizationOwnerContext, PlatformAdminContext, PlatformScope, TenantContext,
    authorize_organization_member, authorize_organization_owner, authorize_platform_administrator,
};
pub use error::DiagnosticError;
pub use identity::{
    AuthFailure, AuthenticatedIdentity, AuthenticatedSession, CsrfToken,
    NormalizedProviderIdentity, OAuthAttemptClaim, OAuthAttemptCreate, OAuthCompletion,
    OAuthCompletionOutcome, OAuthFailureFinalization, OAuthLoginFinalization, ProtocolSecret,
    RetryAfterSeconds, SessionFailure, SessionIssue, SessionRecord, SessionRevocationReason,
    SessionRotation, SessionVerifierHash,
};
pub use ports::{
    AuthenticatedIdentityRepository, BoxFuture, Clock, CurrentSessionInvalidator,
    ExternalIdentityProvider, IdentityBootstrapRepository, OAuthAttemptStore,
    OAuthCallbackFinalizer, OAuthCompletionStore, PlatformGlobalAdministrationRepository,
    PlatformOrganizationAdministrationRepository, PlatformProjectAuthorizationRepository,
    PlatformProjectRoleRepository, PreAuthRateLimiter, ProjectAuthorizationRepository,
    ProjectProjectionRepository, ProjectRoleRepository, SecureRandom, SessionAuthenticator,
    SessionIssuer, SessionRotator, SystemClock, TenantOrganizationRepository,
    UserSelfTenancyRepository, UserSessionInvalidator,
};
pub use projections::{DeveloperProjectProjection, ViewerProjectProjection};
pub use resource_access::*;
pub use tenancy::{
    AddMembershipCommand, AddProjectRoleCommand, AdminAccessReason, CreateOrganizationCommand,
    CurrentOrganizationRecord, IdempotencyInput, MembershipCreation, MembershipPagePosition,
    MembershipRecord, OrganizationCreation, OrganizationPagePosition, OrganizationRecord, Page,
    ProjectRoleAssignmentRecord, ProjectRoleCreation, ProjectRolePagePosition, TenancyFailure,
    UserRecord,
};
pub use tenant_job::{TenantJob, TenantJobScope};
