//! Non-provider application ports introduced by M1.2.

mod authorization;
mod clock;
mod identity;
mod tenancy;

pub use authorization::{
    PlatformProjectAuthorizationRepository, PlatformProjectRoleRepository,
    ProjectAuthorizationRepository, ProjectProjectionRepository, ProjectRoleRepository,
};
pub use clock::{Clock, SystemClock};
pub use identity::{
    AuthenticatedIdentityRepository, BoxFuture, CurrentSessionInvalidator,
    ExternalIdentityProvider, IdentityBootstrapRepository, OAuthAttemptStore,
    OAuthCallbackFinalizer, OAuthCompletionStore, PreAuthRateLimiter, SecureRandom,
    SessionAuthenticator, SessionIssuer, SessionRotator, UserSessionInvalidator,
};
pub use tenancy::{
    PlatformGlobalAdministrationRepository, PlatformOrganizationAdministrationRepository,
    TenantOrganizationRepository, UserSelfTenancyRepository,
};
