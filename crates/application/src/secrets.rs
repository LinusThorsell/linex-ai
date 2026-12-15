//! Write-only secret values and metadata returned by the registry and grant ports.
use crate::{
    AuthorizationGrant, BoxFuture, IdempotencyInput, Page, ProtocolSecret, TenancyFailure,
    ViewSecretMetadata,
    connections::{
        ConnectionAuthority, CredentialBinding, CredentialEncryption, CredentialType,
        EncryptedCredential,
    },
};
pub use linex_domain::secrets::{GrantMetadata, SecretMetadata, VersionMetadata};
use linex_domain::{
    CredentialVersionId, OrganizationId, ProjectId, ProviderConnectionId, Revision, SecretGrantId,
    SecretId, SecretVersionId,
    secrets::{GrantScope, SecretKind},
};

const MAX_PLAINTEXT_BYTES: usize = 65_536;

pub struct SecretValue {
    kind: SecretKind,
    encoded: ProtocolSecret,
}

impl SecretValue {
    /// Encode a process environment value, including the valid empty string.
    ///
    /// # Errors
    ///
    /// NUL cannot be passed to a process and encoded size must be bounded.
    pub fn environment(value: &ProtocolSecret) -> Result<Self, TenancyFailure> {
        let value = value
            .expose_text()
            .map_err(|_| TenancyFailure::InvalidInput)?;
        if value.contains('\0') || value.len() > MAX_PLAINTEXT_BYTES {
            return Err(TenancyFailure::InvalidInput);
        }
        let mut encoded = Vec::with_capacity(1 + value.len());
        // A format byte keeps an empty environment string representable.
        encoded.push(1);
        encoded.extend_from_slice(value.as_bytes());
        Self::encode(SecretKind::AgentEnvironment, encoded)
    }

    /// Encode an OCI credential for the later trusted registry adapter.
    ///
    /// # Errors
    ///
    /// Both fields must be nonempty, free from control characters and bounded.
    pub fn registry(
        username: &ProtocolSecret,
        password: &ProtocolSecret,
    ) -> Result<Self, TenancyFailure> {
        let username = username
            .expose_text()
            .map_err(|_| TenancyFailure::InvalidInput)?;
        let password = password
            .expose_text()
            .map_err(|_| TenancyFailure::InvalidInput)?;
        if username.is_empty()
            || password.is_empty()
            || username.len() > 1024
            || password.len() > MAX_PLAINTEXT_BYTES
            || username
                .chars()
                .chain(password.chars())
                .any(char::is_control)
        {
            return Err(TenancyFailure::InvalidInput);
        }
        let length = u16::try_from(username.len()).map_err(|_| TenancyFailure::InvalidInput)?;
        let mut encoded = Vec::with_capacity(3 + username.len() + password.len());
        encoded.push(1);
        encoded.extend_from_slice(&length.to_be_bytes());
        encoded.extend_from_slice(username.as_bytes());
        encoded.extend_from_slice(password.as_bytes());
        Self::encode(SecretKind::OciRegistry, encoded)
    }

    fn encode(kind: SecretKind, value: Vec<u8>) -> Result<Self, TenancyFailure> {
        let bytes = ProtocolSecret::new(value);
        if bytes.expose().len() > MAX_PLAINTEXT_BYTES {
            return Err(TenancyFailure::InvalidInput);
        }
        Ok(Self {
            kind,
            encoded: bytes,
        })
    }

    #[must_use]
    pub const fn kind(&self) -> SecretKind {
        self.kind
    }

    #[must_use]
    pub const fn encoded(&self) -> &ProtocolSecret {
        &self.encoded
    }
}

#[must_use]
pub const fn credential_type(kind: SecretKind) -> CredentialType {
    match kind {
        SecretKind::OciRegistry => CredentialType::OciRegistrySecret,
        SecretKind::AgentEnvironment => CredentialType::AgentEnvironmentSecret,
    }
}

/// # Errors
///
/// Returns an internal failure if a typed ID no longer satisfies the shared UUID invariant.
pub fn binding(
    organization_id: OrganizationId,
    secret: SecretId,
    version: SecretVersionId,
    kind: SecretKind,
) -> Result<CredentialBinding, TenancyFailure> {
    Ok(CredentialBinding {
        organization_id,
        connection_id: ProviderConnectionId::from_uuid(secret.as_uuid())
            .map_err(|_| TenancyFailure::Internal)?,
        version_id: CredentialVersionId::from_uuid(version.as_uuid())
            .map_err(|_| TenancyFailure::Internal)?,
        credential_type: credential_type(kind),
    })
}

/// # Errors
///
/// Names must be short, nonempty metadata without control characters.
pub fn normalize_name(name: &str) -> Result<&str, TenancyFailure> {
    let name = name.trim();
    if name.is_empty() || name.len() > 160 || name.chars().any(char::is_control) {
        return Err(TenancyFailure::InvalidInput);
    }
    Ok(name)
}

/// Submission contains only an envelope and its exact immutable identity.
pub struct EncryptedSecretValue {
    organization_id: OrganizationId,
    secret: SecretId,
    version: SecretVersionId,
    kind: SecretKind,
    envelope: EncryptedCredential,
}

impl EncryptedSecretValue {
    /// # Errors
    ///
    /// Fails if the currently configured key cannot seal this value.
    pub fn seal(
        encryption: &dyn CredentialEncryption,
        organization_id: OrganizationId,
        secret: SecretId,
        value: &SecretValue,
    ) -> Result<Self, TenancyFailure> {
        let version = SecretVersionId::generate();
        let kind = value.kind();
        let envelope = encryption
            .encrypt(
                binding(organization_id, secret, version, kind)?,
                value.encoded(),
            )
            .map_err(|_| TenancyFailure::Unavailable)?;
        Ok(Self {
            organization_id,
            secret,
            version,
            kind,
            envelope,
        })
    }

    #[must_use]
    pub const fn identity(&self) -> (OrganizationId, SecretId, SecretVersionId, SecretKind) {
        (self.organization_id, self.secret, self.version, self.kind)
    }

    #[must_use]
    pub const fn envelope(&self) -> &EncryptedCredential {
        &self.envelope
    }
}

pub enum SecretChange {
    Replace(EncryptedSecretValue),
    RevokeVersion(SecretVersionId),
    Remove,
}

pub enum ProjectSecretReader {
    Project(AuthorizationGrant<ViewSecretMetadata>),
    Administrator(ConnectionAuthority, ProjectId),
}

pub struct CreateSecret {
    pub display_name: String,
    pub value: EncryptedSecretValue,
    pub idempotency: IdempotencyInput,
}

pub struct CreateGrant {
    pub project: ProjectId,
    pub secret: SecretId,
    pub scope: GrantScope,
    pub idempotency: IdempotencyInput,
}

pub trait SecretRepository: Send + Sync {
    fn list_secrets(
        &self,
        authority: ConnectionAuthority,
        after: Option<SecretId>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<SecretMetadata>, TenancyFailure>>;
    fn list_secret_versions(
        &self,
        authority: ConnectionAuthority,
        secret: SecretId,
        after: Option<Revision>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<VersionMetadata>, TenancyFailure>>;
    fn create_secret(
        &self,
        authority: ConnectionAuthority,
        command: CreateSecret,
    ) -> BoxFuture<'_, Result<SecretMetadata, TenancyFailure>>;
    fn change_secret(
        &self,
        authority: ConnectionAuthority,
        secret: SecretId,
        expected: Revision,
        change: SecretChange,
    ) -> BoxFuture<'_, Result<SecretMetadata, TenancyFailure>>;
    fn list_project_grants(
        &self,
        reader: ProjectSecretReader,
        after: Option<SecretGrantId>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<GrantMetadata>, TenancyFailure>>;
    fn create_grant(
        &self,
        authority: ConnectionAuthority,
        command: CreateGrant,
    ) -> BoxFuture<'_, Result<GrantMetadata, TenancyFailure>>;
    fn revoke_grant(
        &self,
        authority: ConnectionAuthority,
        project: ProjectId,
        grant: SecretGrantId,
        expected_project_revision: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}

/// Only the authenticated Supervisor adapter may request delivery after it
/// validates the worker identity and execution capability. No HTTP DTO uses this type.
pub enum SecretUse<'a> {
    Environment(linex_domain::project_settings::EnvironmentStage),
    Registry {
        grant: SecretGrantId,
        hostname: &'a str,
        repository: &'a str,
    },
}

#[derive(Debug)]
pub struct AdmittedSecret {
    pub version: SecretVersionId,
    pub environment_name: Option<String>,
    /// Trusted adapter receives encoded bytes only for the selected operation.
    pub material: ProtocolSecret,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SecretUseFailure {
    AssignmentUnavailable,
    SecretUnavailable,
    Unavailable,
}

pub trait ExecutionSecretRepository: Send + Sync {
    fn admit_secret_use<'a>(
        &'a self,
        assignment: crate::codex_credentials::execution::ExecutionCredentialScope,
        requested: SecretUse<'a>,
        encryption: &'a dyn CredentialEncryption,
    ) -> BoxFuture<'a, Result<Vec<AdmittedSecret>, SecretUseFailure>>;
}

pub mod environment;
pub mod oci;
