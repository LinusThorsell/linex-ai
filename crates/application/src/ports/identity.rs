//! Narrow asynchronous ports for external identity, OAuth persistence, and sessions.

use core::{future::Future, pin::Pin};

use linex_domain::{CorrelationId, SessionId, UserId, UtcTimestamp};

use crate::identity::{
    AuthFailure, AuthenticatedIdentity, NormalizedProviderIdentity, OAuthAttemptClaim,
    OAuthAttemptCreate, OAuthCompletion, OAuthCompletionOutcome, OAuthFailureFinalization,
    OAuthLoginFinalization, ProtocolSecret, SessionRecord,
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

/// Atomic numeric-ID resolution and mutable snapshot refresh.
pub trait IdentityRepository: Send + Sync {
    fn resolve_and_refresh(
        &self,
        identity: NormalizedProviderIdentity,
    ) -> BoxFuture<'_, Result<AuthenticatedIdentity, AuthFailure>>;

    fn get(&self, user_id: UserId) -> BoxFuture<'_, Result<AuthenticatedIdentity, AuthFailure>>;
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

/// Minimal M2.1 server-side session boundary, extended by M2.2.
pub trait SessionStore: Send + Sync {
    fn issue(
        &self,
        id: SessionId,
        user_id: UserId,
        verifier_hash: [u8; 32],
        previous_verifier_hash: Option<[u8; 32]>,
    ) -> BoxFuture<'_, Result<SessionRecord, AuthFailure>>;

    fn authenticate(
        &self,
        verifier_hash: [u8; 32],
    ) -> BoxFuture<'_, Result<SessionRecord, AuthFailure>>;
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
