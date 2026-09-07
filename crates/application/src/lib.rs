//! Application-layer foundations for the Linex modular monolith.

pub mod authorization;
pub mod context;
pub mod error;
pub mod identity;
pub mod ports;
pub mod tenancy;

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
    BoxFuture, Clock, CurrentSessionInvalidator, ExternalIdentityProvider, IdentityRepository,
    OAuthAttemptStore, OAuthCallbackFinalizer, OAuthCompletionStore, PreAuthRateLimiter,
    ProjectAuthorizationRepository, SecureRandom, SessionAuthenticator, SessionIssuer,
    SessionRotator, SystemClock, TenancyRepository, UserSessionInvalidator,
};
pub use tenancy::{
    AddMembershipCommand, AddProjectRoleCommand, AdminAccessReason, CreateOrganizationCommand,
    CurrentOrganizationRecord, IdempotencyInput, MembershipCreation, MembershipPagePosition,
    MembershipRecord, OrganizationCreation, OrganizationPagePosition, OrganizationRecord, Page,
    ProjectRoleAssignmentRecord, ProjectRoleCreation, ProjectRolePagePosition, TenancyFailure,
    UserRecord,
};
