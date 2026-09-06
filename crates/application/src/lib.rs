//! Application-layer foundations for the Linex modular monolith.

pub mod context;
pub mod error;
pub mod identity;
pub mod ports;

pub use context::{PlatformAdminContext, PlatformScope, TenantContext};
pub use error::DiagnosticError;
pub use identity::{
    AuthFailure, AuthenticatedIdentity, NormalizedProviderIdentity, OAuthAttemptClaim,
    OAuthAttemptCreate, OAuthCompletion, OAuthCompletionOutcome, OAuthFailureFinalization,
    OAuthLoginFinalization, ProtocolSecret, RetryAfterSeconds, SessionRecord,
};
pub use ports::{
    BoxFuture, Clock, ExternalIdentityProvider, IdentityRepository, OAuthAttemptStore,
    OAuthCallbackFinalizer, OAuthCompletionStore, PreAuthRateLimiter, SecureRandom, SessionStore,
    SystemClock,
};
