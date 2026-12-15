//! Application-layer foundations for the Linex modular monolith.

pub mod authorization;
pub mod codex_credentials;
pub mod connections;
pub mod context;
pub mod error;
pub mod git_connections;
pub mod identity;
pub mod key_lifecycle;
pub mod plane_ingestion;
pub mod ports;
pub mod projections;
pub mod projects;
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
    RetryAfterSeconds, SessionCleanupDecision, SessionCleanupFacts, SessionCleanupRevocation,
    SessionFailure, SessionIssue, SessionRecord, SessionRevocationReason, SessionRotation,
    SessionVerifierHash, decide_session_cleanup,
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
    AddMembershipCommand, AddProjectRoleCommand, AdminAccessReason, CleanupBatchSize,
    CreateOrganizationCommand, CurrentOrganizationRecord, EligibleUserFacts,
    EmailAdmissionCandidate, IdempotencyInput, IdempotencyOperation, InvalidCleanupBatchSize,
    MembershipCreation, MembershipMutationDecision, MembershipMutationPlan, MembershipPagePosition,
    MembershipRecord, OrganizationCreation, OrganizationPagePosition, OrganizationRecord,
    OwnerCountRequired, Page, ProjectRoleAssignmentRecord, ProjectRoleCreation,
    ProjectRolePagePosition, TenancyFailure, UserRecord, decide_email_admission,
    decide_email_admission_cardinality, decide_membership_mutation,
    decide_project_role_assignment_target, plan_membership_mutation,
};
pub use tenant_job::{TenantJob, TenantJobScope};
pub mod project_settings;
pub mod project_setup;
pub mod workflow;

pub mod secrets;
