//! Non-provider application ports introduced by M1.2.

mod clock;
mod identity;
mod tenancy;

pub use clock::{Clock, SystemClock};
pub use identity::{
    BoxFuture, CurrentSessionInvalidator, ExternalIdentityProvider, IdentityRepository,
    OAuthAttemptStore, OAuthCallbackFinalizer, OAuthCompletionStore, PreAuthRateLimiter,
    SecureRandom, SessionAuthenticator, SessionIssuer, SessionRotator, UserSessionInvalidator,
};
pub use tenancy::TenancyRepository;
