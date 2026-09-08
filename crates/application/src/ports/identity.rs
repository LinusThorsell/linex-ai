//! Narrow asynchronous ports for external identity, OAuth persistence, and sessions.

use core::{future::Future, pin::Pin};

use linex_domain::{CorrelationId, SessionId, UserId, UtcTimestamp};

use crate::identity::{
    AuthFailure, AuthenticatedIdentity, AuthenticatedSession, NormalizedProviderIdentity,
    OAuthAttemptClaim, OAuthAttemptCreate, OAuthCompletion, OAuthCompletionOutcome,
    OAuthFailureFinalization, OAuthLoginFinalization, ProtocolSecret, SessionFailure, SessionIssue,
    SessionRecord, SessionRotation, SessionVerifierHash,
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Provider adapter for exactly the human GitHub OAuth discovery operation.
pub trait ExternalIdentityProvider: Send + Sync {
    /// Builds a fixed-origin provider authorization URL.
    ///
    /// # Errors
    ///
    /// Returns a stable [`AuthFailure`] if protocol inputs or configured
    /// provider endpoints cannot produce a valid authorization URL.
    fn authorization_url(
        &self,
        state: &ProtocolSecret,
        pkce_challenge: &str,
        callback_url: &str,
    ) -> Result<String, AuthFailure>;

    fn discover<'a>(
        &'a self,
        authorization_code: ProtocolSecret,
        pkce_verifier: ProtocolSecret,
        callback_url: &'a str,
    ) -> BoxFuture<'a, Result<NormalizedProviderIdentity, AuthFailure>>;
}

/// Persistence boundary for short-lived, one-time OAuth attempts.
pub trait OAuthAttemptStore: Send + Sync {
    fn create(
        &self,
        attempt: OAuthAttemptCreate,
    ) -> BoxFuture<'_, Result<UtcTimestamp, AuthFailure>>;

    fn claim(
        &self,
        state_hash: [u8; 32],
        browser_binding_hash: [u8; 32],
    ) -> BoxFuture<'_, Result<OAuthAttemptClaim, AuthFailure>>;
}

/// Atomic persistence boundary for a claimed OAuth attempt and its browser handoff.
pub trait OAuthCallbackFinalizer: Send + Sync {
    fn finalize_login(
        &self,
        finalization: OAuthLoginFinalization,
    ) -> BoxFuture<'_, Result<SessionRecord, AuthFailure>>;

    fn finalize_failure(
        &self,
        finalization: OAuthFailureFinalization,
    ) -> BoxFuture<'_, Result<(), AuthFailure>>;
}

/// Unauthenticated bootstrap boundary for atomic numeric-ID resolution and
/// mutable provider snapshot refresh.
pub trait IdentityBootstrapRepository: Send + Sync {
    fn resolve_and_refresh(
        &self,
        identity: NormalizedProviderIdentity,
    ) -> BoxFuture<'_, Result<AuthenticatedIdentity, AuthFailure>>;
}

/// Current-user identity projection. It cannot load an arbitrary user ID.
pub trait AuthenticatedIdentityRepository: Send + Sync {
    fn get_current(
        &self,
        authenticated: crate::AuthenticatedUserContext,
    ) -> BoxFuture<'_, Result<AuthenticatedIdentity, AuthFailure>>;
}

/// Persistence boundary for the safe, non-authorizing browser outcome shuttle.
pub trait OAuthCompletionStore: Send + Sync {
    fn create(
        &self,
        verifier_hash: [u8; 32],
        outcome: OAuthCompletionOutcome,
        request_id: CorrelationId,
    ) -> BoxFuture<'_, Result<(), AuthFailure>>;

    fn consume(
        &self,
        verifier_hash: [u8; 32],
    ) -> BoxFuture<'_, Result<OAuthCompletion, AuthFailure>>;
}

/// Issues a new independently usable browser session.
pub trait SessionIssuer: Send + Sync {
    fn issue(&self, issue: SessionIssue) -> BoxFuture<'_, Result<SessionRecord, SessionFailure>>;
}

/// Authenticates and conditionally renews one browser session atomically.
pub trait SessionAuthenticator: Send + Sync {
    fn authenticate_and_renew(
        &self,
        verifier_hash: SessionVerifierHash,
    ) -> BoxFuture<'_, Result<AuthenticatedSession, SessionFailure>>;
}

/// Commits invalidation of the current browser session.
pub trait CurrentSessionInvalidator: Send + Sync {
    fn revoke_current(&self, session_id: SessionId) -> BoxFuture<'_, Result<(), SessionFailure>>;
}

/// Revokes every active global identity session for one user.
pub trait UserSessionInvalidator: Send + Sync {
    fn revoke_all_for_user(&self, user_id: UserId) -> BoxFuture<'_, Result<u64, SessionFailure>>;
}

/// Atomically rotates one active session without extending its absolute life.
pub trait SessionRotator: Send + Sync {
    fn rotate(
        &self,
        rotation: SessionRotation,
    ) -> BoxFuture<'_, Result<SessionRecord, SessionFailure>>;
}

/// Replica-safe rate limiting for public pre-authentication endpoints.
pub trait PreAuthRateLimiter: Send + Sync {
    fn check(&self, client_ip: &str, kind: &'static str) -> BoxFuture<'_, Result<(), AuthFailure>>;
}

/// Operating-system cryptographic randomness behind an injectable seam.
pub trait SecureRandom: Send + Sync {
    /// Returns exactly `length` cryptographically secure random bytes.
    ///
    /// # Errors
    ///
    /// Returns [`AuthFailure::Internal`] when the operating system random
    /// source is unavailable.
    fn bytes(&self, length: usize) -> Result<ProtocolSecret, AuthFailure>;
}
