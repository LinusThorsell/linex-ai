//! Application-layer foundations for the Linex modular monolith.

pub mod context;
pub mod error;
pub mod identity;
pub mod ports;

pub use context::{PlatformAdminContext, PlatformScope, TenantContext};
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
    SecureRandom, SessionAuthenticator, SessionIssuer, SessionRotator, SystemClock,
    UserSessionInvalidator,
};
