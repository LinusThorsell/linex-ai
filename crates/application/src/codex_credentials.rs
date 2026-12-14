//! Codex connection policy, safe projections and storage boundary.

pub mod execution;
pub mod service;

use linex_domain::{
    ConnectionOperationId, CredentialVersionId, OrganizationId, ProviderConnectionId, UtcTimestamp,
};

use crate::{
    AuthorizationGrant, BoxFuture, IdempotencyInput, ProtocolSecret, TenancyFailure,
    ViewProjectCredentialHealth,
    connections::{
        ConnectionAuthority, ConnectionHealth, CredentialBinding, CredentialType,
        EncryptedCredential,
    },
};

pub const DEVICE_ATTEMPT_SECONDS: i64 = 10 * 60;
pub const DEVICE_REQUEST_REPLAY_SECONDS: i64 = 24 * 60 * 60;
pub const DEVICE_LEASE_SECONDS: i64 = 20;
pub const DEVICE_HEARTBEAT_SECONDS: u64 = 5;
pub const MAX_AUTH_BUNDLE_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CodexCredentialKind {
    ApiKey,
    ChatGpt,
}

impl CodexCredentialKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ApiKey => "api_key",
            Self::ChatGpt => "chatgpt",
        }
    }

    #[must_use]
    pub const fn credential_type(self) -> CredentialType {
        match self {
            Self::ApiKey => CredentialType::CodexApiKey,
            Self::ChatGpt => CredentialType::CodexChatGpt,
        }
    }

    #[must_use]
    pub fn from_storage(kind: &str) -> Option<Self> {
        match kind {
            "api_key" => Some(Self::ApiKey),
            "chatgpt" => Some(Self::ChatGpt),
            _ => None,
        }
    }
}

/// The organization itself is the logical credential resource, including
/// when its active version is absent.
///
/// # Errors
/// Rejects an invalid organization identifier.
pub fn binding(
    organization_id: OrganizationId,
    version_id: CredentialVersionId,
    credential_type: CredentialType,
) -> Result<CredentialBinding, TenancyFailure> {
    Ok(CredentialBinding {
        organization_id,
        connection_id: ProviderConnectionId::from_uuid(organization_id.as_uuid())
            .map_err(|_| TenancyFailure::Internal)?,
        version_id,
        credential_type,
    })
}

/// # Errors
/// Rejects an invalid organization or attempt identifier.
pub fn challenge_binding(
    organization_id: OrganizationId,
    attempt: ConnectionOperationId,
) -> Result<CredentialBinding, TenancyFailure> {
    binding(
        organization_id,
        CredentialVersionId::from_uuid(attempt.as_uuid()).map_err(|_| TenancyFailure::Internal)?,
        CredentialType::CodexDeviceChallenge,
    )
}

#[derive(Debug)]
pub struct ApiKey(ProtocolSecret);

impl ApiKey {
    /// # Errors
    /// Rejects keys that exceed the input bound or contain non-header bytes.
    pub fn new(value: ProtocolSecret) -> Result<Self, TenancyFailure> {
        let bytes = value.expose();
        if !(12..=4096).contains(&bytes.len()) || !bytes.iter().all(u8::is_ascii_graphic) {
            return Err(TenancyFailure::InvalidInput);
        }
        Ok(Self(value))
    }

    #[must_use]
    pub const fn secret(&self) -> &ProtocolSecret {
        &self.0
    }

    #[must_use]
    pub fn last_four(&self) -> String {
        let value = self.0.expose();
        value[value.len() - 4..]
            .iter()
            .copied()
            .map(char::from)
            .collect()
    }
}

#[derive(Debug)]
pub struct DeviceCode(ProtocolSecret);

impl DeviceCode {
    /// # Errors
    /// Rejects an invalid or oversized code from the device provider.
    pub fn new(value: ProtocolSecret) -> Result<Self, ConnectionHealth> {
        let code = value.expose();
        if !(5..=32).contains(&code.len())
            || !code
                .iter()
                .all(|&b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
            || !code.iter().any(u8::is_ascii_alphanumeric)
        {
            return Err(ConnectionHealth::InvalidResponse);
        }
        Ok(Self(value))
    }

    #[must_use]
    pub const fn secret(&self) -> &ProtocolSecret {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatGptAccount {
    pub masked_identity: String,
    pub plan: &'static str,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CredentialMetadata {
    ApiKey {
        last_four: String,
    },
    ChatGpt {
        masked_identity: String,
        plan: String,
    },
}

impl CredentialMetadata {
    #[must_use]
    pub const fn kind(&self) -> CodexCredentialKind {
        match self {
            Self::ApiKey { .. } => CodexCredentialKind::ApiKey,
            Self::ChatGpt { .. } => CodexCredentialKind::ChatGpt,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CredentialStatus {
    pub revision: i64,
    pub current: Option<ActiveCredential>,
}

#[derive(Clone, Debug)]
pub struct ActiveCredential {
    pub version: CredentialVersionId,
    pub metadata: CredentialMetadata,
    pub health: ConnectionHealth,
    pub checked_at: UtcTimestamp,
    pub last_success_at: Option<UtcTimestamp>,
    pub rate: execution::RateObservation,
}

pub struct CredentialTestCheckout {
    pub version: CredentialVersionId,
    pub kind: CodexCredentialKind,
    pub binding: CredentialBinding,
    pub envelope: EncryptedCredential,
    pub generation: i64,
    pub observed: i64,
    pub issued: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CredentialCheck {
    pub health: ConnectionHealth,
    pub rate: execution::RateObservation,
}

impl From<ConnectionHealth> for CredentialCheck {
    fn from(health: ConnectionHealth) -> Self {
        Self {
            health,
            rate: execution::RateObservation::default(),
        }
    }
}

pub struct CredentialCandidate {
    pub version: CredentialVersionId,
    pub metadata: CredentialMetadata,
    pub envelope: EncryptedCredential,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceState {
    Starting,
    AwaitingUser,
    Connected,
    Failed,
    RestartRequired,
}

impl DeviceState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::AwaitingUser => "awaiting_user",
            Self::Connected => "connected",
            Self::Failed => "failed",
            Self::RestartRequired => "restart_required",
        }
    }

    #[must_use]
    pub fn from_storage(state: &str) -> Option<Self> {
        match state {
            "starting" => Some(Self::Starting),
            "awaiting_user" => Some(Self::AwaitingUser),
            "connected" => Some(Self::Connected),
            "failed" => Some(Self::Failed),
            "restart_required" => Some(Self::RestartRequired),
            _ => None,
        }
    }

    #[must_use]
    pub const fn is_pending(self) -> bool {
        matches!(self, Self::Starting | Self::AwaitingUser)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceLease {
    pub attempt: ConnectionOperationId,
    pub owner: ConnectionOperationId,
}

impl DeviceLease {
    #[must_use]
    pub fn is_current(
        self,
        owner: ConnectionOperationId,
        now: UtcTimestamp,
        until: UtcTimestamp,
        expires: UtcTimestamp,
    ) -> bool {
        self.owner == owner && now < until && now < expires
    }
}

#[derive(Clone, Debug)]
pub struct DeviceAttempt {
    pub id: ConnectionOperationId,
    pub state: DeviceState,
    pub expires_at: UtcTimestamp,
    pub finished_at: Option<UtcTimestamp>,
    pub error_code: Option<String>,
    pub challenge: Option<EncryptedCredential>,
}

pub struct DeviceAdmission {
    pub attempt: DeviceAttempt,
    pub started: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum DeviceFailure {
    Provider(ConnectionHealth),
    RevisionConflict,
    Forbidden,
    RestartRequired,
}

impl DeviceFailure {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Provider(health) => health_error(health),
            Self::RevisionConflict => "revision_conflict",
            Self::Forbidden => "forbidden",
            Self::RestartRequired => "restart_required",
        }
    }

    #[must_use]
    pub const fn state(self) -> DeviceState {
        match self {
            Self::RestartRequired => DeviceState::RestartRequired,
            _ => DeviceState::Failed,
        }
    }
}

#[must_use]
pub const fn health_error(health: ConnectionHealth) -> &'static str {
    match health {
        ConnectionHealth::Denied | ConnectionHealth::Missing => "credential_unhealthy",
        ConnectionHealth::RateLimited => "provider_rate_limited",
        ConnectionHealth::InvalidResponse => "provider_invalid_response",
        _ => "service_unavailable",
    }
}

pub trait CodexCredentialRepository: Send + Sync {
    fn credential_status(
        &self,
        authority: ConnectionAuthority,
    ) -> BoxFuture<'_, Result<CredentialStatus, TenancyFailure>>;
    fn project_credential_status(
        &self,
        authority: AuthorizationGrant<ViewProjectCredentialHealth>,
    ) -> BoxFuture<'_, Result<CredentialStatus, TenancyFailure>>;
    fn activate_credential(
        &self,
        authority: ConnectionAuthority,
        expected_revision: i64,
        candidate: CredentialCandidate,
    ) -> BoxFuture<'_, Result<CredentialStatus, TenancyFailure>>;
    fn checkout_for_test(
        &self,
        authority: ConnectionAuthority,
        expected_revision: i64,
    ) -> BoxFuture<'_, Result<CredentialTestCheckout, TenancyFailure>>;
    fn record_test(
        &self,
        authority: ConnectionAuthority,
        expected_revision: i64,
        checkout: CredentialTestCheckout,
        check: CredentialCheck,
    ) -> BoxFuture<'_, Result<CredentialStatus, TenancyFailure>>;
    fn remove_credential(
        &self,
        authority: ConnectionAuthority,
        expected_revision: i64,
    ) -> BoxFuture<'_, Result<CredentialStatus, TenancyFailure>>;
    fn start_device_attempt(
        &self,
        authority: ConnectionAuthority,
        expected_revision: i64,
        lease: DeviceLease,
        idempotency: IdempotencyInput,
    ) -> BoxFuture<'_, Result<DeviceAdmission, TenancyFailure>>;
    fn device_attempt(
        &self,
        authority: ConnectionAuthority,
        id: Option<ConnectionOperationId>,
    ) -> BoxFuture<'_, Result<Option<DeviceAttempt>, TenancyFailure>>;
    fn publish_device_challenge(
        &self,
        authority: ConnectionAuthority,
        lease: DeviceLease,
        challenge: EncryptedCredential,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
    fn renew_device_attempt(
        &self,
        authority: ConnectionAuthority,
        lease: DeviceLease,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
    fn finish_device_attempt(
        &self,
        authority: ConnectionAuthority,
        lease: DeviceLease,
        result: Result<CredentialCandidate, DeviceFailure>,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
    /// Scrub an exact lease after current actor authority was lost.
    fn reject_revoked_device_attempt(
        &self,
        authority: ConnectionAuthority,
        lease: DeviceLease,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_api_key_validation_and_debug_keep_the_value_private() {
        let key = ApiKey::new(ProtocolSecret::new(b"synthetic-check-only-Q1Z9".to_vec())).unwrap();
        assert_eq!(key.last_four(), "Q1Z9");
        assert!(!format!("{key:?}").contains("synthetic"));
        for malformed in [b"too-short".as_slice(), b"synthetic\r\nheader-break"] {
            assert!(ApiKey::new(ProtocolSecret::new(malformed.to_vec())).is_err());
        }
    }

    #[test]
    fn device_lease_rejects_other_replica_and_exact_deadlines() {
        let owner = ConnectionOperationId::generate();
        let lease = DeviceLease {
            attempt: ConnectionOperationId::generate(),
            owner,
        };
        let now = UtcTimestamp::from_unix_timestamp_micros(1_800_000_000_000_000).unwrap();
        let later = UtcTimestamp::from_unix_timestamp_micros(1_800_000_005_000_000).unwrap();
        assert!(lease.is_current(owner, now, later, later));
        assert!(!lease.is_current(ConnectionOperationId::generate(), now, later, later));
        assert!(!lease.is_current(owner, now, now, later));
        assert!(!lease.is_current(owner, now, later, now));
    }
}
