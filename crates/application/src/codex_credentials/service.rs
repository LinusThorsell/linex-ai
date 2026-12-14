use std::sync::Arc;

use linex_domain::{ConnectionOperationId, CredentialVersionId, OrganizationId};

use super::{
    ApiKey, CodexCredentialRepository, CredentialCandidate, CredentialMetadata, CredentialStatus,
    DeviceAttempt, DeviceCode, MAX_AUTH_BUNDLE_BYTES, binding, challenge_binding,
};
use crate::{
    ProtocolSecret, TenancyFailure,
    connections::{
        ConnectionAuthority, ConnectionHealth, CredentialEncryption, EncryptedCredential,
    },
    ports::providers::{CodexAuthProvider, CompletedDeviceLogin},
};

#[derive(Clone, Copy, Debug)]
pub enum CredentialFailure {
    Storage(TenancyFailure),
    Provider(ConnectionHealth),
}

impl From<TenancyFailure> for CredentialFailure {
    fn from(value: TenancyFailure) -> Self {
        Self::Storage(value)
    }
}

pub struct CodexCredentialService {
    pub repository: Arc<dyn CodexCredentialRepository>,
    pub provider: Arc<dyn CodexAuthProvider>,
    pub encryption: Arc<dyn CredentialEncryption>,
}

impl CodexCredentialService {
    /// # Errors
    /// Fails for a rejected key, revoked authority, or a stale or unavailable head.
    pub async fn connect_api_key(
        &self,
        authority: ConnectionAuthority,
        expected_revision: i64,
        input: ProtocolSecret,
    ) -> Result<CredentialStatus, CredentialFailure> {
        let key = ApiKey::new(input)?;
        let org = authority.organization_id()?;
        let current = self.repository.credential_status(authority.clone()).await?;
        if current.revision != expected_revision {
            return Err(TenancyFailure::RevisionConflict.into());
        }
        let health = self.provider.check_api_key(&key).await;
        if health != ConnectionHealth::Healthy {
            return Err(CredentialFailure::Provider(health));
        }
        let metadata = CredentialMetadata::ApiKey {
            last_four: key.last_four(),
        };
        let candidate = self.candidate(org, metadata, key.secret())?;
        drop(key);
        self.repository
            .activate_credential(authority, expected_revision, candidate)
            .await
            .map_err(Into::into)
    }

    /// # Errors
    /// Fails when the authorized head cannot be loaded or has changed.
    pub async fn test(
        &self,
        authority: ConnectionAuthority,
        expected_revision: i64,
    ) -> Result<CredentialStatus, CredentialFailure> {
        let (active, envelope) = self
            .repository
            .checkout_for_test(authority.clone(), expected_revision)
            .await?;
        let kind = active.metadata.kind();
        let associated = binding(
            authority.organization_id()?,
            active.version,
            kind.credential_type(),
        )?;
        let health = match self.encryption.decrypt(associated, &envelope) {
            Ok(secret) => match active.metadata {
                CredentialMetadata::ApiKey { .. } => match ApiKey::new(secret) {
                    Ok(key) => self.provider.check_api_key(&key).await,
                    Err(_) => ConnectionHealth::InvalidResponse,
                },
                CredentialMetadata::ChatGpt { .. } => self.provider.check_chatgpt(&secret).await,
            },
            Err(_) => ConnectionHealth::Unavailable,
        };
        self.repository
            .record_test(authority, expected_revision, active.version, health)
            .await
            .map_err(Into::into)
    }

    /// # Errors
    /// Rejects an invalid bundle or unavailable credential encryption.
    pub fn seal_device_login(
        &self,
        organization: OrganizationId,
        login: CompletedDeviceLogin,
    ) -> Result<CredentialCandidate, TenancyFailure> {
        if !(1..=MAX_AUTH_BUNDLE_BYTES).contains(&login.bundle.expose().len()) {
            return Err(TenancyFailure::InvalidInput);
        }
        let metadata = CredentialMetadata::ChatGpt {
            masked_identity: login.account.masked_identity,
            plan: login.account.plan.to_owned(),
        };
        self.candidate(organization, metadata, &login.bundle)
    }

    fn candidate(
        &self,
        organization: OrganizationId,
        metadata: CredentialMetadata,
        value: &ProtocolSecret,
    ) -> Result<CredentialCandidate, TenancyFailure> {
        let version = CredentialVersionId::generate();
        let associated = binding(organization, version, metadata.kind().credential_type())?;
        let envelope = self
            .encryption
            .encrypt(associated, value)
            .map_err(|_| TenancyFailure::Unavailable)?;
        Ok(CredentialCandidate {
            version,
            metadata,
            envelope,
        })
    }

    /// # Errors
    /// Fails when the attempt cannot be bound to the code or encryption is unavailable.
    pub fn seal_challenge(
        &self,
        organization: OrganizationId,
        attempt: ConnectionOperationId,
        code: &DeviceCode,
    ) -> Result<EncryptedCredential, TenancyFailure> {
        self.encryption
            .encrypt(challenge_binding(organization, attempt)?, code.secret())
            .map_err(|_| TenancyFailure::Unavailable)
    }

    /// # Errors
    /// Fails if a retained challenge cannot be authenticated and decoded.
    pub fn open_challenge(
        &self,
        organization: OrganizationId,
        attempt: &DeviceAttempt,
    ) -> Result<Option<DeviceCode>, TenancyFailure> {
        let Some(challenge) = &attempt.challenge else {
            return Ok(None);
        };
        let code = self
            .encryption
            .decrypt(challenge_binding(organization, attempt.id)?, challenge)
            .map_err(|_| TenancyFailure::Unavailable)?;
        DeviceCode::new(code)
            .map(Some)
            .map_err(|_| TenancyFailure::Unavailable)
    }
}
