//! Provider connection application values. No HTTP, database, or vendor payloads.
pub mod limiter;
pub mod policy;
pub mod service;

use crate::{
    BoxFuture, IdempotencyInput, OrganizationOwnerContext, Page, PlatformAdminContext,
    PlatformScope, ProtocolSecret, TenancyFailure,
};
use core::fmt;
use linex_domain::{
    AdministrativeReason, ConnectionOperationId, CorrelationId, CredentialVersionId,
    OrganizationId, ProviderConnectionId, Revision, UserId, UtcTimestamp,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EncryptionFailure;

impl fmt::Display for EncryptionFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("credential encryption unavailable")
    }
}
impl std::error::Error for EncryptionFailure {}

/// A credential type is a closed discriminator, never untrusted user input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CredentialType {
    TicketApiKey,
    GitAppAuthorizationMaterial,
    GitAppDiscoveryMaterial,
    TicketWebhookSecret,
    CodexApiKey,
    CodexChatGpt,
    CodexDeviceChallenge,
    CodexChatGptRefresh,
    OciRegistrySecret,
    AgentEnvironmentSecret,
}
impl CredentialType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TicketApiKey => "ticket_api_key",
            Self::GitAppAuthorizationMaterial => "git_app_authorization_material",
            Self::GitAppDiscoveryMaterial => "git_app_discovery_material",
            Self::TicketWebhookSecret => "ticket_webhook_secret",
            Self::CodexApiKey => "codex_api_key",
            Self::CodexChatGpt => "codex_chatgpt",
            Self::CodexDeviceChallenge => "codex_device_challenge",
            Self::CodexChatGptRefresh => "codex_chatgpt_refresh",
            Self::OciRegistrySecret => "oci_registry_secret",
            Self::AgentEnvironmentSecret => "agent_environment_secret",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CredentialBinding {
    pub organization_id: OrganizationId,
    pub connection_id: ProviderConnectionId,
    pub version_id: CredentialVersionId,
    pub credential_type: CredentialType,
}

/// Storage-only envelope. Deliberately has no serialization or plaintext getter.
#[derive(Clone)]
pub struct EncryptedCredential {
    pub algorithm: String,
    pub key_version: String,
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
}
impl fmt::Debug for EncryptedCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("EncryptedCredential(<redacted>)")
    }
}

pub trait CredentialEncryption: Send + Sync {
    /// # Errors
    /// Fails closed for invalid input or unavailable key/random material.
    fn encrypt(
        &self,
        binding: CredentialBinding,
        plaintext: &ProtocolSecret,
    ) -> Result<EncryptedCredential, EncryptionFailure>;
    /// # Errors
    /// Fails closed on tampering, unknown keys, format or associated-data mismatch.
    fn decrypt(
        &self,
        binding: CredentialBinding,
        envelope: &EncryptedCredential,
    ) -> Result<ProtocolSecret, EncryptionFailure>;
    fn key_versions(&self) -> Vec<String>;
}

/// Sealed authority keeps tenant ownership separate from audited platform access.
#[derive(Clone, Debug)]
pub enum ConnectionAuthority {
    Owner(OrganizationOwnerContext),
    Administrator {
        context: PlatformAdminContext,
        reason: AdministrativeReason,
    },
}
impl ConnectionAuthority {
    #[must_use]
    pub fn audit_reason(&self) -> Option<&str> {
        match self {
            Self::Owner(_) => None,
            Self::Administrator { reason, .. } => Some(reason.as_str()),
        }
    }
    /// # Errors
    /// Global administrator scope is never a tenant connection authority.
    pub fn organization_id(&self) -> Result<OrganizationId, TenancyFailure> {
        match self {
            Self::Owner(owner) => Ok(owner.organization_id()),
            Self::Administrator { context, .. } => match context.scope() {
                PlatformScope::Organization(id) => Ok(id),
                PlatformScope::Global => Err(TenancyFailure::Forbidden),
            },
        }
    }
    #[must_use]
    pub fn actor(&self) -> UserId {
        match self {
            Self::Owner(owner) => owner.user_id(),
            Self::Administrator { context, .. } => context.administrator_id(),
        }
    }
    #[must_use]
    pub fn correlation_id(&self) -> CorrelationId {
        match self {
            Self::Owner(owner) => owner.correlation_id(),
            Self::Administrator { context, .. } => context.correlation_id(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionHealth {
    Unchecked,
    Healthy,
    Denied,
    Missing,
    RateLimited,
    Unavailable,
    InvalidResponse,
}
impl ConnectionHealth {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unchecked => "unchecked",
            Self::Healthy => "healthy",
            Self::Denied => "denied",
            Self::Missing => "missing",
            Self::RateLimited => "rate_limited",
            Self::Unavailable => "unavailable",
            Self::InvalidResponse => "invalid_response",
        }
    }
    #[must_use]
    pub fn from_failure(kind: crate::ports::providers::FailureKind) -> Self {
        use crate::ports::providers::FailureKind;
        match kind {
            FailureKind::Denied => Self::Denied,
            FailureKind::Missing => Self::Missing,
            FailureKind::Throttled => Self::RateLimited,
            FailureKind::InvalidData
            | FailureKind::InvalidInput
            | FailureKind::InvalidContinuation
            | FailureKind::ExpiredContinuation => Self::InvalidResponse,
            _ => Self::Unavailable,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ConnectionRecord {
    pub id: ProviderConnectionId,
    pub display_name: String,
    pub workspace_slug: String,
    pub revision: Revision,
    pub created_at: UtcTimestamp,
    pub removed_at: Option<UtcTimestamp>,
    pub health: ConnectionHealth,
    pub checked_at: Option<UtcTimestamp>,
    pub retry_at: Option<UtcTimestamp>,
}

/// M3.4 supplies the authoritative project mapping; a project grant alone never
/// permits an arbitrary shared connection ID. This projection has no key fields.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectConnectionHealth {
    pub health: ConnectionHealth,
    pub checked_at: Option<UtcTimestamp>,
    pub retry_at: Option<UtcTimestamp>,
}
pub trait ProjectConnectionHealthRepository: Send + Sync {
    fn selected_connection_health(
        &self,
        grant: crate::AuthorizationGrant<crate::ViewProjectCredentialHealth>,
    ) -> BoxFuture<'_, Result<ProjectConnectionHealth, TenancyFailure>>;
}

/// Validated metadata is bounded before any persistence or provider call.
#[derive(Clone, Debug)]
pub struct ConnectionMetadata {
    display_name: String,
    workspace_slug: String,
}
impl ConnectionMetadata {
    /// # Errors
    /// Rejects controls, invalid path components, and excessive input without reflection.
    pub fn new(display_name: &str, workspace_slug: String) -> Result<Self, TenancyFailure> {
        let display_name = display_name.trim().to_owned();
        if display_name.is_empty()
            || display_name.len() > 128
            || display_name.chars().any(char::is_control)
            || !valid_workspace(&workspace_slug)
        {
            return Err(TenancyFailure::InvalidInput);
        }
        Ok(Self {
            display_name,
            workspace_slug,
        })
    }
    #[must_use]
    pub fn display_name(&self) -> &str {
        &self.display_name
    }
    #[must_use]
    pub fn workspace_slug(&self) -> &str {
        &self.workspace_slug
    }
}
#[must_use]
pub fn valid_workspace(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && value.as_bytes()[0].is_ascii_alphanumeric()
        && value.as_bytes()[value.len() - 1].is_ascii_alphanumeric()
}

pub struct CreateConnection {
    pub id: ProviderConnectionId,
    pub version_id: CredentialVersionId,
    pub metadata: ConnectionMetadata,
    pub envelope: EncryptedCredential,
    pub idempotency: IdempotencyInput,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionOperationKind {
    Test,
    Discover,
}
impl ConnectionOperationKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Test => "test",
            Self::Discover => "discover",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionOperationState {
    Pending,
    Running,
    Succeeded,
    Failed,
    Canceled,
}
impl ConnectionOperationState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
        }
    }
    #[must_use]
    pub const fn terminal(self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed | Self::Canceled)
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveredProject {
    pub id: String,
    pub name: String,
}
#[derive(Clone, Debug)]
pub struct ConnectionOperationRecord {
    pub id: ConnectionOperationId,
    pub connection_id: ProviderConnectionId,
    pub kind: ConnectionOperationKind,
    pub state: ConnectionOperationState,
    pub workspace_slug: String,
    pub health: ConnectionHealth,
    pub created_at: UtcTimestamp,
    pub finished_at: Option<UtcTimestamp>,
    pub retry_at: Option<UtcTimestamp>,
    pub projects: Vec<DiscoveredProject>,
    pub complete: bool,
}

#[derive(Clone, Debug)]
pub struct ConnectionLease {
    pub operation: ConnectionOperationRecord,
    pub binding: CredentialBinding,
    pub connection_revision: Revision,
    pub fence: i64,
    pub attempt: u16,
}

/// Narrow connection persistence. Every method rechecks current authority and RLS.
pub trait ConnectionRepository: Send + Sync {
    fn create(
        &self,
        authority: ConnectionAuthority,
        command: CreateConnection,
    ) -> BoxFuture<'_, Result<ConnectionRecord, TenancyFailure>>;
    fn list(
        &self,
        authority: ConnectionAuthority,
        after: Option<ProviderConnectionId>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ConnectionRecord>, TenancyFailure>>;
    fn read(
        &self,
        authority: ConnectionAuthority,
        id: ProviderConnectionId,
    ) -> BoxFuture<'_, Result<ConnectionRecord, TenancyFailure>>;
    fn remove(
        &self,
        authority: ConnectionAuthority,
        id: ProviderConnectionId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
    fn request_operation(
        &self,
        authority: ConnectionAuthority,
        id: ProviderConnectionId,
        expected: Revision,
        kind: ConnectionOperationKind,
        workspace: String,
        idempotency: IdempotencyInput,
    ) -> BoxFuture<'_, Result<ConnectionOperationRecord, TenancyFailure>>;
    fn operation(
        &self,
        authority: ConnectionAuthority,
        connection_id: ProviderConnectionId,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<ConnectionOperationRecord, TenancyFailure>>;
    fn claim(
        &self,
        authority: ConnectionAuthority,
        connection_id: ProviderConnectionId,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<Option<ConnectionLease>, TenancyFailure>>;
    fn credential(
        &self,
        authority: ConnectionAuthority,
        lease: ConnectionLease,
    ) -> BoxFuture<'_, Result<EncryptedCredential, TenancyFailure>>;
    fn complete(
        &self,
        authority: ConnectionAuthority,
        lease: ConnectionLease,
        health: ConnectionHealth,
        projects: Vec<DiscoveredProject>,
        complete: bool,
        retry_seconds: Option<u32>,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
    /// Cross-tenant catalog query returns only key-version labels, no ciphertext.
    fn required_key_versions(&self) -> BoxFuture<'_, Result<Vec<String>, TenancyFailure>>;
}
