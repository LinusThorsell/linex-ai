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
    AccountSuspended,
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
    AccountSuspended,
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
#[derive(Clone, Debug)]
pub struct OAuthLoginFinalization {
    pub attempt_id: OAuthAttemptId,
    pub user_id: UserId,
    pub session_id: SessionId,
    pub session_verifier_hash: SessionVerifierHash,
    pub session_csrf_token: CsrfToken,
    pub previous_session_verifier_hash: Option<SessionVerifierHash>,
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

/// Recoverable session-bound CSRF proof.
///
/// This value cannot authenticate a request without the separate `HttpOnly`
/// session credential. Debug output is deliberately redacted because the
/// browser-visible proof remains sensitive request material.
#[derive(Clone)]
pub struct CsrfToken(Zeroizing<Vec<u8>>);

impl CsrfToken {
    pub const LENGTH: usize = 32;

    #[must_use]
    pub fn new(value: [u8; Self::LENGTH]) -> Self {
        Self(Zeroizing::new(value.to_vec()))
    }

    /// Constructs a token from an exact database byte representation.
    ///
    /// # Errors
    ///
    /// Returns [`SessionFailure::Internal`] for an invalid trusted-adapter
    /// representation.
    pub fn from_bytes(value: Vec<u8>) -> Result<Self, SessionFailure> {
        let value = Zeroizing::new(value);
        if value.len() != Self::LENGTH {
            return Err(SessionFailure::Internal);
        }
        Ok(Self(value))
    }

    /// Copies an exact short-lived random source into zeroizing storage.
    ///
    /// # Errors
    ///
    /// Returns [`SessionFailure::Internal`] if the source is not 32 bytes.
    pub fn from_slice(value: &[u8]) -> Result<Self, SessionFailure> {
        Self::from_bytes(value.to_vec())
    }

    #[must_use]
    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for CsrfToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("CsrfToken(<redacted>)")
    }
}

/// Hash-only lookup value for an opaque browser session credential.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct SessionVerifierHash([u8; 32]);

impl SessionVerifierHash {
    #[must_use]
    pub const fn new(value: [u8; 32]) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn expose(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for SessionVerifierHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SessionVerifierHash(<redacted>)")
    }
}

/// Stable internal reason recorded when a session is invalidated.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionRevocationReason {
    CurrentLogout,
    Rotation,
    UserWide,
    SchemaUpgrade,
}

/// Revocation state relevant to bounded session-retention cleanup.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionCleanupRevocation {
    Active,
    Rotation,
    Other,
}

impl SessionCleanupRevocation {
    /// Reduces a persisted revocation reason to the cleanup-policy distinction.
    #[must_use]
    pub const fn from_reason(reason: Option<SessionRevocationReason>) -> Self {
        match reason {
            None => Self::Active,
            Some(SessionRevocationReason::Rotation) => Self::Rotation,
            Some(
                SessionRevocationReason::CurrentLogout
                | SessionRevocationReason::UserWide
                | SessionRevocationReason::SchemaUpgrade,
            ) => Self::Other,
        }
    }
}

/// PostgreSQL-time facts consumed by the application-owned cleanup policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SessionCleanupFacts {
    pub revocation: SessionCleanupRevocation,
    pub inactivity_deadline_reached: bool,
    pub absolute_deadline_reached: bool,
}

/// Typed result used by the adapter to retain or delete a locked row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionCleanupDecision {
    Retain,
    Delete,
}

/// Owns rotation-lineage retention and session cleanup eligibility.
#[must_use]
pub const fn decide_session_cleanup(facts: SessionCleanupFacts) -> SessionCleanupDecision {
    let delete = match facts.revocation {
        SessionCleanupRevocation::Active => {
            facts.inactivity_deadline_reached || facts.absolute_deadline_reached
        }
        SessionCleanupRevocation::Rotation => facts.absolute_deadline_reached,
        SessionCleanupRevocation::Other => true,
    };
    if delete {
        SessionCleanupDecision::Delete
    } else {
        SessionCleanupDecision::Retain
    }
}

impl SessionRevocationReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CurrentLogout => "current_logout",
            Self::Rotation => "rotation",
            Self::UserWide => "user_wide",
            Self::SchemaUpgrade => "schema_upgrade",
        }
    }
}

/// Stable session-specific failure categories crossing persistence seams.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionFailure {
    Invalid,
    Unavailable,
    Internal,
}

/// Inputs for issuing one opaque session and its independent CSRF binding.
#[derive(Clone, Debug)]
pub struct SessionIssue {
    pub id: SessionId,
    pub user_id: UserId,
    pub verifier_hash: SessionVerifierHash,
    pub csrf_token: CsrfToken,
}

/// Inputs for atomically replacing one authenticated session.
#[derive(Clone, Debug)]
pub struct SessionRotation {
    pub current_session_id: SessionId,
    pub replacement_session_id: SessionId,
    pub replacement_verifier_hash: SessionVerifierHash,
    pub replacement_csrf_token: CsrfToken,
}

/// Final-format server-side session projection after issuance or rotation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SessionRecord {
    pub id: SessionId,
    pub user_id: UserId,
    pub inactivity_expires_at: UtcTimestamp,
    pub absolute_expires_at: UtcTimestamp,
    pub cookie_max_age_seconds: u64,
}

/// Active authenticated session state loaded authoritatively from PostgreSQL.
#[derive(Clone, Debug)]
pub struct AuthenticatedSession {
    pub id: SessionId,
    pub user_id: UserId,
    pub inactivity_expires_at: UtcTimestamp,
    pub absolute_expires_at: UtcTimestamp,
    pub csrf_token: CsrfToken,
    pub renewed: bool,
}

#[cfg(test)]
mod tests {
    use super::{
        CsrfToken, ProtocolSecret, SessionCleanupDecision, SessionCleanupFacts,
        SessionCleanupRevocation, SessionVerifierHash, decide_session_cleanup,
    };

    #[test]
    fn session_cleanup_policy_covers_every_revocation_and_deadline_combination() {
        use SessionCleanupDecision::{Delete, Retain};
        use SessionCleanupRevocation::{Active, Other, Rotation};

        for (revocation, inactivity, absolute, expected) in [
            (Active, false, false, Retain),
            (Active, false, true, Delete),
            (Active, true, false, Delete),
            (Active, true, true, Delete),
            (Rotation, false, false, Retain),
            (Rotation, false, true, Delete),
            (Rotation, true, false, Retain),
            (Rotation, true, true, Delete),
            (Other, false, false, Delete),
            (Other, false, true, Delete),
            (Other, true, false, Delete),
            (Other, true, true, Delete),
        ] {
            assert_eq!(
                decide_session_cleanup(SessionCleanupFacts {
                    revocation,
                    inactivity_deadline_reached: inactivity,
                    absolute_deadline_reached: absolute,
                }),
                expected,
                "revocation={revocation:?}, inactivity={inactivity}, absolute={absolute}"
            );
        }
    }

    #[test]
    fn protocol_secret_debug_is_always_redacted() {
        let secret = ProtocolSecret::new(b"oauth-secret-canary".to_vec());
        let rendered = format!("{secret:?}");
        assert_eq!(rendered, "ProtocolSecret(<redacted>)");
        assert!(!rendered.contains("canary"));
    }

    #[test]
    fn session_security_values_have_redacted_debug_output() {
        assert_eq!(
            format!("{:?}", CsrfToken::new([0xA5; 32])),
            "CsrfToken(<redacted>)"
        );
        assert_eq!(
            format!("{:?}", SessionVerifierHash::new([0xB6; 32])),
            "SessionVerifierHash(<redacted>)"
        );
    }
}
