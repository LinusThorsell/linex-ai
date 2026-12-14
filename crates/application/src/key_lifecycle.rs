//! Deployment-only lifecycle policy and authenticated envelope rotation.

use std::collections::BTreeSet;

use linex_domain::{CorrelationId, CredentialKeyRotationId, GitHubUserId, UserId, UtcTimestamp};

use crate::{
    AuthenticatedIdentity, AuthenticatedUserContext, PlatformAdminContext, PlatformScope,
    authorize_platform_administrator,
    connections::{CredentialBinding, EncryptedCredential, EncryptionFailure},
};

pub trait CredentialRekey: Send + Sync {
    fn supports(&self, version: &str) -> bool;

    /// # Errors
    /// Fails closed if either key is unavailable or the exact source does not authenticate.
    fn rekey(
        &self,
        binding: CredentialBinding,
        source: &EncryptedCredential,
        destination: &str,
    ) -> Result<EncryptedCredential, EncryptionFailure>;
}

#[derive(Clone, Copy, Debug)]
pub struct KeyLifecycleAuthority {
    context: AuthenticatedUserContext,
    github_user_id: GitHubUserId,
}

impl KeyLifecycleAuthority {
    /// # Errors
    /// Rejects an identity without the configured numeric platform authority.
    pub fn authorize(
        context: AuthenticatedUserContext,
        identity: &AuthenticatedIdentity,
        allowlist: &BTreeSet<i64>,
    ) -> Result<Self, KeyLifecycleFailure> {
        authorize_platform_administrator(context, identity, allowlist, PlatformScope::Global)
            .map_err(|_| KeyLifecycleFailure::Forbidden)?;
        Ok(Self {
            context,
            github_user_id: identity.github_user_id,
        })
    }

    /// Reconstruct intent authority from persisted provenance. The adapter
    /// must still lock and verify the active user and immutable identity.
    ///
    /// # Errors
    /// Rejects a numeric identity removed from the configured platform allowlist.
    pub fn reauthorize(
        actor: UserId,
        github_user_id: GitHubUserId,
        correlation: CorrelationId,
        allowlist: &BTreeSet<i64>,
    ) -> Result<Self, KeyLifecycleFailure> {
        if !allowlist.contains(&github_user_id.get()) {
            return Err(KeyLifecycleFailure::Forbidden);
        }
        Ok(Self {
            context: AuthenticatedUserContext::from_authenticated_session(actor, correlation),
            github_user_id,
        })
    }

    #[must_use]
    pub const fn scope(self, scope: PlatformScope) -> PlatformAdminContext {
        PlatformAdminContext::new(self.context.user_id(), scope, self.context.correlation_id())
    }

    #[must_use]
    pub const fn github_user_id(self) -> GitHubUserId {
        self.github_user_id
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RotationReason {
    ScheduledRotation,
    SuspectedExposure,
    KeyAge,
}

impl RotationReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ScheduledRotation => "scheduled_rotation",
            Self::SuspectedExposure => "suspected_exposure",
            Self::KeyAge => "key_age",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupEvidenceKind {
    AgedOut,
    SeparateRecovery,
}

impl BackupEvidenceKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AgedOut => "aged_out",
            Self::SeparateRecovery => "separate_recovery",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BackupEvidence {
    pub evidence_id: CorrelationId,
    pub kind: BackupEvidenceKind,
    pub covered_through: UtcTimestamp,
}

impl BackupEvidence {
    /// # Errors
    /// Rejects evidence that does not cover the live verification watermark,
    /// claims future coverage, or predates the required PostgreSQL backup age.
    pub fn verify(
        self,
        verified: UtcTimestamp,
        now: UtcTimestamp,
    ) -> Result<(), KeyLifecycleFailure> {
        const RETENTION_MICROS: i128 = 30 * 24 * 60 * 60 * 1_000_000;
        if self.covered_through < verified
            || self.covered_through > now
            || (self.kind == BackupEvidenceKind::AgedOut
                && now.unix_timestamp_micros() - verified.unix_timestamp_micros()
                    < RETENTION_MICROS)
        {
            return Err(KeyLifecycleFailure::BackupEvidenceInsufficient);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum KeyLifecycleFailure {
    #[error("forbidden")]
    Forbidden,
    #[error("rotation_not_found")]
    NotFound,
    #[error("rotation_conflict")]
    Conflict,
    #[error("key_material_unavailable")]
    KeyUnavailable,
    #[error("backup_evidence_insufficient")]
    BackupEvidenceInsufficient,
    #[error("live_credential_reference")]
    LiveReference,
    #[error("key_inventory_unavailable")]
    Unavailable,
}

#[derive(Clone, Debug)]
pub struct RotationStatus {
    pub id: CredentialKeyRotationId,
    pub actor: UserId,
    pub correlation: CorrelationId,
    pub source: String,
    pub destination: String,
    pub state: String,
    pub envelopes_rotated: i64,
    pub error_code: Option<String>,
    pub live_verified_at: Option<UtcTimestamp>,
    pub retired_at: Option<UtcTimestamp>,
}

#[must_use]
pub fn valid_key_version(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 128
        && version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

/// Facts read while cutover excludes concurrent credential writers.
pub struct CutoverFacts<'a> {
    pub writer: Option<&'a str>,
    pub source_catalogued: bool,
    pub rotation_open: bool,
    pub destination_previously_closed: bool,
}

impl CutoverFacts<'_> {
    /// # Errors
    /// Rejects conflicting work, reuse of a closed version, and a mismatched
    /// writer. An unenrolled source is valid only before the first cutover.
    pub fn verify(&self, source: &str, destination: &str) -> Result<(), KeyLifecycleFailure> {
        if self.rotation_open
            || self.destination_previously_closed
            || self.writer.is_some_and(|writer| {
                !self.source_catalogued || (writer != source && writer != destination)
            })
        {
            return Err(KeyLifecycleFailure::Conflict);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutover_admits_empty_installations_and_rejects_closed_key_labels() {
        let empty = CutoverFacts {
            writer: None,
            source_catalogued: false,
            rotation_open: false,
            destination_previously_closed: false,
        };
        assert_eq!(empty.verify("source", "destination"), Ok(()));
        let closed_destination = CutoverFacts {
            writer: Some("source"),
            source_catalogued: true,
            destination_previously_closed: true,
            ..empty
        };
        assert_eq!(
            closed_destination.verify("source", "destination"),
            Err(KeyLifecycleFailure::Conflict)
        );
    }

    #[test]
    fn backup_evidence_covers_live_watermark_and_real_retention_window() {
        let verified = UtcTimestamp::from_unix_timestamp_micros(1_800_000_000_000_000).unwrap();
        let before = UtcTimestamp::from_unix_timestamp_micros(1_799_999_999_999_999).unwrap();
        let later = UtcTimestamp::from_unix_timestamp_micros(1_802_592_000_000_000).unwrap();
        let aged = BackupEvidence {
            evidence_id: CorrelationId::generate(),
            kind: BackupEvidenceKind::AgedOut,
            covered_through: verified,
        };
        assert_eq!(
            aged.verify(verified, verified),
            Err(KeyLifecycleFailure::BackupEvidenceInsufficient)
        );
        assert_eq!(aged.verify(verified, later), Ok(()));
        let separate = BackupEvidence {
            kind: BackupEvidenceKind::SeparateRecovery,
            ..aged
        };
        assert_eq!(separate.verify(verified, verified), Ok(()));
        for invalid in [before, later] {
            assert_eq!(
                BackupEvidence {
                    covered_through: invalid,
                    ..separate
                }
                .verify(verified, verified),
                Err(KeyLifecycleFailure::BackupEvidenceInsufficient)
            );
        }
    }
}
