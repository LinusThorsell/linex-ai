//! Application-owned ports. Adapters depend inward on these contracts.

mod authorization;
mod clock;
mod identity;
pub mod providers;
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
