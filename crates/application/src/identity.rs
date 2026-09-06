//! Application-owned identity and authentication boundary values.

use core::fmt;

use linex_domain::{
    CorrelationId, DisplayName, GitHubLogin, GitHubUserId, OAuthAttemptId, SessionId, UserId,
    UtcTimestamp, VerifiedEmailSnapshot, VerifiedEmailStatus,
};
use zeroize::Zeroizing;

/// Sensitive short-lived protocol bytes that erase their owned allocation on drop.
pub struct ProtocolSecret(Zeroizing<Vec<u8>>);

impl ProtocolSecret {
    #[must_use]
    pub fn new(value: Vec<u8>) -> Self {
        Self(Zeroizing::new(value))
    }

    #[must_use]
    pub fn expose(&self) -> &[u8] {
        &self.0
    }

    /// Borrows the protocol value as UTF-8 for the adapter boundary that needs it.
    ///
    /// # Errors
    ///
    /// Returns [`AuthFailure::InvalidFlow`] when the secret is not valid UTF-8.
    pub fn expose_text(&self) -> Result<&str, AuthFailure> {
        core::str::from_utf8(&self.0).map_err(|_| AuthFailure::InvalidFlow)
    }
}

impl fmt::Debug for ProtocolSecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ProtocolSecret(<redacted>)")
    }
}

/// Stable value-free authentication failure categories crossing adapter seams.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthFailure {
    InvalidFlow,
    ProviderDenied,
    EmailVerificationRequired,
    InvalidScope,
    InvalidProviderResponse,
    ProviderUnavailable,
    RateLimited(RetryAfterSeconds),
    PersistenceUnavailable,
    Internal,
}

/// Positive bounded retry delay safe to expose through HTTP and completion state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RetryAfterSeconds(u32);

impl RetryAfterSeconds {
    pub const MAXIMUM: u32 = 86_400;

    /// Constructs a positive retry delay no longer than one day.
    ///
    /// # Errors
    ///
    /// Returns [`AuthFailure::Internal`] when a trusted adapter supplies an
    /// invalid delay.
    pub const fn new(value: u32) -> Result<Self, AuthFailure> {
        if value == 0 || value > Self::MAXIMUM {
            return Err(AuthFailure::Internal);
        }
        Ok(Self(value))
    }

    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// Complete normalized identity returned by the GitHub adapter without a token.
#[derive(Debug)]
pub struct NormalizedProviderIdentity {
    pub github_user_id: GitHubUserId,
    pub login: GitHubLogin,
    pub display_name: Option<DisplayName>,
    pub verified_emails: VerifiedEmailSnapshot,
}

/// Result of the atomic local identity resolution and profile refresh.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthenticatedIdentity {
    pub user_id: UserId,
    pub github_user_id: GitHubUserId,
    pub login: String,
    pub display_name: Option<String>,
    pub verified_email_status: VerifiedEmailStatus,
}

/// Values needed to create one pending OAuth attempt.
#[derive(Debug)]
pub struct OAuthAttemptCreate {
    pub id: OAuthAttemptId,
    pub state_hash: [u8; 32],
    pub browser_binding_hash: [u8; 32],
    pub pkce_verifier: ProtocolSecret,
}

/// One successful atomic callback claim.
#[derive(Debug)]
pub struct OAuthAttemptClaim {
    pub id: OAuthAttemptId,
    pub pkce_verifier: ProtocolSecret,
}

/// Safe one-time browser completion outcome.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OAuthCompletionOutcome {
    Authenticated,
    InvalidFlow,
    ProviderDenied,
    EmailVerificationRequired,
    InvalidScope,
    ProviderUnavailable,
    RateLimited(RetryAfterSeconds),
}

/// Completion record returned only after atomic one-time consumption.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OAuthCompletion {
    pub outcome: OAuthCompletionOutcome,
    pub request_id: CorrelationId,
}

/// Atomic successful OAuth-to-final-session handoff inputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OAuthLoginFinalization {
    pub attempt_id: OAuthAttemptId,
    pub user_id: UserId,
    pub session_id: SessionId,
    pub session_verifier_hash: [u8; 32],
    pub previous_session_verifier_hash: Option<[u8; 32]>,
    pub completion_verifier_hash: [u8; 32],
    pub request_id: CorrelationId,
}

/// Atomic claimed-attempt failure plus safe completion inputs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OAuthFailureFinalization {
    pub attempt_id: OAuthAttemptId,
    pub outcome: OAuthCompletionOutcome,
    pub completion_verifier_hash: [u8; 32],
    pub request_id: CorrelationId,
}

/// Minimal final-format server-side session projection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SessionRecord {
    pub id: SessionId,
    pub user_id: UserId,
    pub inactivity_expires_at: UtcTimestamp,
    pub absolute_expires_at: UtcTimestamp,
    pub revoked: bool,
}

#[cfg(test)]
mod tests {
    use super::ProtocolSecret;

    #[test]
    fn protocol_secret_debug_is_always_redacted() {
        let secret = ProtocolSecret::new(b"oauth-secret-canary".to_vec());
        let rendered = format!("{secret:?}");
        assert_eq!(rendered, "ProtocolSecret(<redacted>)");
        assert!(!rendered.contains("canary"));
    }
}
