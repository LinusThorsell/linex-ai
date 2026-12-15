//! OCI check and Supervisor ports. Registry and runtime payloads stay in adapters.
use linex_domain::{
    DomainEventId, Revision, SecretGrantId, SecretId, SecretVersionId, UtcTimestamp,
    secrets::{RegistryImage, RegistryRepository, Sha256Digest},
};

use crate::{
    BoxFuture, ProtocolSecret, TenancyFailure,
    codex_credentials::execution::ExecutionCredentialScope,
    connections::{ConnectionAuthority, CredentialEncryption},
};

use super::{ExecutionSecretRepository, SecretUse, SecretUseFailure};

/// The only plaintext representation understood by an OCI adapter.
pub struct RegistryCredential(ProtocolSecret);

impl RegistryCredential {
    /// # Errors
    /// Rejects invalid stored format or a username that is ambiguous in Basic auth.
    pub fn decode(material: ProtocolSecret) -> Result<Self, OciFailure> {
        let value = Self(material);
        let (username, _) = value.fields().ok_or(OciFailure::Unavailable)?;
        if username.contains(':') {
            return Err(OciFailure::Denied);
        }
        Ok(value)
    }

    #[must_use]
    pub fn fields(&self) -> Option<(&str, &str)> {
        let bytes = self.0.expose();
        let [1, high, low, payload @ ..] = bytes else {
            return None;
        };
        let (username, password) =
            payload.split_at_checked(usize::from(u16::from_be_bytes([*high, *low])))?;
        let username = std::str::from_utf8(username).ok()?;
        let password = std::str::from_utf8(password).ok()?;
        (!username.is_empty() && !password.is_empty()).then_some((username, password))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OciFailure {
    PolicyDenied,
    Denied,
    Missing,
    RateLimited,
    Unverified,
    InvalidImage,
    Timeout,
    Unavailable,
    RuntimeUnavailable,
    CleanupUnverified,
}

impl OciFailure {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PolicyDenied => "policy_denied",
            Self::Denied => "denied",
            Self::Missing => "missing",
            Self::RateLimited => "rate_limited",
            Self::Unverified => "unverified",
            Self::InvalidImage => "invalid_image",
            Self::Timeout => "timeout",
            Self::Unavailable => "unavailable",
            Self::RuntimeUnavailable => "runtime_unavailable",
            Self::CleanupUnverified => "cleanup_unverified",
        }
    }

    #[must_use]
    pub const fn requires_worker_disposal(self) -> bool {
        matches!(self, Self::CleanupUnverified)
    }
}

#[derive(Clone)]
pub struct OciCheck {
    pub secret: SecretId,
    pub version: SecretVersionId,
    pub revision: Revision,
    pub target: RegistryRepository,
}

pub struct OciCheckObservation {
    pub request: OciCheck,
    pub checked_at: UtcTimestamp,
    pub result: Result<(), OciFailure>,
}

pub struct AdmittedOciCheck {
    pub fence: OciCheckFence,
    pub credential: RegistryCredential,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OciCheckFence {
    pub target_generation: DomainEventId,
    pub organization_revision: i64,
    pub owner_membership_revision: Option<i64>,
}

pub trait OciCheckRepository: Send + Sync {
    fn admit_oci_check<'a>(
        &'a self,
        actor: &'a ConnectionAuthority,
        check: &'a OciCheck,
        encryption: &'a dyn CredentialEncryption,
    ) -> BoxFuture<'a, Result<AdmittedOciCheck, TenancyFailure>>;

    fn finish_oci_check<'a>(
        &'a self,
        actor: &'a ConnectionAuthority,
        request: OciCheck,
        fence: OciCheckFence,
        result: Result<(), OciFailure>,
    ) -> BoxFuture<'a, Result<OciCheckObservation, TenancyFailure>>;
}

pub trait OciRegistryCheck: Send + Sync {
    fn check<'a>(
        &'a self,
        target: &'a RegistryRepository,
        credential: RegistryCredential,
    ) -> BoxFuture<'a, Result<(), OciFailure>>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OciPullRequest {
    pub image: RegistryImage,
    pub grant: SecretGrantId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PulledImage {
    pub manifest: Sha256Digest,
    pub image_id: Sha256Digest,
}

/// One verified worker request and its exact, transactionally admitted secret.
pub struct AdmittedOciPull {
    image: RegistryImage,
    version: SecretVersionId,
    credential: RegistryCredential,
}

impl AdmittedOciPull {
    #[must_use]
    pub fn into_parts(self) -> (RegistryImage, SecretVersionId, RegistryCredential) {
        (self.image, self.version, self.credential)
    }
}

pub trait TrustedOciPull: Send + Sync {
    fn pull(&self, admitted: AdmittedOciPull) -> BoxFuture<'_, Result<PulledImage, OciFailure>>;
}

/// Trusted channel proofs. Never use agent input to populate either proof.
pub struct OciWorkerProofs<'a> {
    pub generation_identity: &'a ProtocolSecret,
    pub execution_capability: &'a ProtocolSecret,
}

pub const OCI_PULL_AUDIENCE: &str = "oci_pull";

/// M6.4 implements this with current database generation/capability verifiers.
/// Its authorization fence must cover admission even when a proof rotates
/// without replacing the assignment. No production verifier is installed yet.
pub trait OciWorkerAuthorization: Send + Sync {
    fn authorize_oci_pull<'a>(
        &'a self,
        proofs: OciWorkerProofs<'a>,
    ) -> BoxFuture<'a, Result<ExecutionCredentialScope, SecretUseFailure>>;
}

/// Manager-side adapter entry point. The worker HTTP route stays disabled until
/// the authoritative ADR-0002 verifier is available.
///
/// # Errors
/// Rejects invalid worker proofs, stale assignments and unavailable secret pins.
pub async fn admit_pull(
    authority: &dyn OciWorkerAuthorization,
    proofs: OciWorkerProofs<'_>,
    repository: &dyn ExecutionSecretRepository,
    encryption: &dyn CredentialEncryption,
    request: &OciPullRequest,
) -> Result<AdmittedOciPull, SecretUseFailure> {
    let assignment = authority.authorize_oci_pull(proofs).await?;
    let target = request.image.target();
    let mut admitted = repository
        .admit_secret_use(
            assignment,
            SecretUse::Registry {
                grant: request.grant,
                hostname: target.hostname(),
                repository: target.repository(),
            },
            encryption,
        )
        .await?;
    if admitted.len() != 1 {
        return Err(SecretUseFailure::SecretUnavailable);
    }
    let entry = admitted.pop().ok_or(SecretUseFailure::SecretUnavailable)?;
    if entry.environment_name.is_some() {
        return Err(SecretUseFailure::SecretUnavailable);
    }
    Ok(AdmittedOciPull {
        image: request.image.clone(),
        version: entry.version,
        credential: RegistryCredential::decode(entry.material)
            .map_err(|_| SecretUseFailure::SecretUnavailable)?,
    })
}
