//! Durable connection vocabulary. SQL, HTTP and provider payloads stay outside.
use super::PermissionRequirement;
use crate::{
    BoxFuture, IdempotencyInput, Page, TenancyFailure,
    connections::{
        ConnectionAuthority, ConnectionOperationState, CredentialBinding, EncryptedCredential,
        limiter::{Admission, RatePolicy, Reservation},
    },
    ports::providers::{
        InstallationRequestTarget, InstalledRepository, RateObservation, ResourceScope,
    },
};
use core::fmt;
use linex_domain::{
    ConnectionOperationId, CredentialVersionId, GitHubUserId, ProviderConnectionId, Revision,
    UtcTimestamp,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GitConnectionState {
    Pending,
    Active,
    Invalid,
    Removed,
}
impl GitConnectionState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Active => "active",
            Self::Invalid => "invalid",
            Self::Removed => "removed",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GitHealthCode {
    Unchecked,
    Ready,
    PermissionMissing,
    Archived,
    Disabled,
    Empty,
    Denied,
    Missing,
    RateLimited,
    Unavailable,
    InvalidResponse,
    VerificationRequired,
    Removed,
    Forbidden,
}
impl GitHealthCode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unchecked => "unchecked",
            Self::Ready => "ready",
            Self::PermissionMissing => "permission_missing",
            Self::Archived => "archived",
            Self::Disabled => "disabled",
            Self::Empty => "empty",
            Self::Denied => "denied",
            Self::Missing => "missing",
            Self::RateLimited => "rate_limited",
            Self::Unavailable => "unavailable",
            Self::InvalidResponse => "invalid_response",
            Self::VerificationRequired => "verification_required",
            Self::Removed => "removed",
            Self::Forbidden => "forbidden",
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
pub struct GitConnectionRecord {
    pub id: ProviderConnectionId,
    pub installation_id: i64,
    pub display_name: String,
    pub account_id: Option<i64>,
    pub account_name: Option<String>,
    pub state: GitConnectionState,
    pub revision: Revision,
    pub created_at: UtcTimestamp,
    pub verified_at: Option<UtcTimestamp>,
    pub removed_at: Option<UtcTimestamp>,
}

#[derive(Clone, Debug)]
pub struct GitRepositoryRecord {
    pub repository: InstalledRepository,
    pub health: GitHealthCode,
    pub missing_permissions: Vec<PermissionRequirement>,
    pub checked_at: Option<UtcTimestamp>,
    pub invalidated_at: Option<UtcTimestamp>,
}

pub struct GitRepositoryPage {
    pub revision: Revision,
    pub page: Page<GitRepositoryRecord>,
}

#[derive(Clone, Debug)]
pub struct GitOperationRecord {
    pub id: ConnectionOperationId,
    pub connection_id: ProviderConnectionId,
    pub repository_id: Option<i64>,
    pub state: crate::connections::ConnectionOperationState,
    pub health: GitHealthCode,
    pub created_at: UtcTimestamp,
    pub expires_at: Option<UtcTimestamp>,
    pub finished_at: Option<UtcTimestamp>,
    pub retry_at: Option<UtcTimestamp>,
}

/// Opaque hashes never become log metadata or a browser DTO.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct GitProtocolHashes {
    pub state: [u8; 32],
    pub browser_binding: [u8; 32],
}

/// Versioned encrypted-at-rest browser protocol material. It contains no human
/// OAuth token, App user token, installation token or authorization code.
pub struct GitProtocolMaterial {
    verifier: crate::ProtocolSecret,
    state: crate::ProtocolSecret,
    browser_binding: crate::ProtocolSecret,
}
impl fmt::Debug for GitProtocolMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GitProtocolMaterial(<redacted>)")
    }
}
impl GitProtocolMaterial {
    /// # Errors
    /// Requires three canonical base64url representations of 32 random bytes.
    pub fn new(
        verifier: crate::ProtocolSecret,
        state: crate::ProtocolSecret,
        browser_binding: crate::ProtocolSecret,
    ) -> Result<Self, TenancyFailure> {
        for value in [&verifier, &state, &browser_binding] {
            let value = value.expose();
            if value.len() != 43
                || !value
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(b))
                || !b"AEIMQUYcgkosw048".contains(&value[42])
            {
                return Err(TenancyFailure::InvalidInput);
            }
        }
        Ok(Self {
            verifier,
            state,
            browser_binding,
        })
    }
    #[must_use]
    pub fn encode(&self) -> crate::ProtocolSecret {
        let mut bytes = Vec::with_capacity(130);
        bytes.push(1);
        for value in [&self.verifier, &self.state, &self.browser_binding] {
            bytes.extend_from_slice(value.expose());
        }
        crate::ProtocolSecret::new(bytes)
    }
    /// # Errors
    /// Rejects unknown versions, noncanonical tokens and length/trailing data.
    pub fn decode(encoded: &crate::ProtocolSecret) -> Result<Self, TenancyFailure> {
        let bytes = encoded.expose();
        if bytes.len() != 130 || bytes[0] != 1 {
            return Err(TenancyFailure::InvalidInput);
        }
        Self::new(
            crate::ProtocolSecret::new(bytes[1..44].to_vec()),
            crate::ProtocolSecret::new(bytes[44..87].to_vec()),
            crate::ProtocolSecret::new(bytes[87..130].to_vec()),
        )
    }
    #[must_use]
    pub const fn state(&self) -> &crate::ProtocolSecret {
        &self.state
    }
    #[must_use]
    pub const fn browser_binding(&self) -> &crate::ProtocolSecret {
        &self.browser_binding
    }
    #[must_use]
    pub const fn verifier(&self) -> &crate::ProtocolSecret {
        &self.verifier
    }
    #[must_use]
    pub fn into_verifier(self) -> crate::ProtocolSecret {
        self.verifier
    }
}
impl fmt::Debug for GitProtocolHashes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("GitProtocolHashes(<redacted>)")
    }
}

pub enum GitAuthorizationMode {
    Connect {
        id: ProviderConnectionId,
        installation_id: i64,
        display_name: String,
    },
    Refresh {
        id: ProviderConnectionId,
        expected: Revision,
    },
}
pub struct CreateGitAuthorization {
    pub mode: GitAuthorizationMode,
    pub id: ConnectionOperationId,
    pub verifier_version: CredentialVersionId,
    pub envelope: EncryptedCredential,
    pub hashes: GitProtocolHashes,
    pub idempotency: IdempotencyInput,
    pub app_id: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GitOperationKind {
    Authorization,
    RepositoryInspection(i64),
}

#[derive(Clone, Debug)]
pub struct GitLease {
    pub operation_id: ConnectionOperationId,
    pub connection_id: ProviderConnectionId,
    pub installation_id: i64,
    pub app_id: i64,
    pub github_user_id: i64,
    pub connection_revision: Revision,
    pub generation: i64,
    pub fence: i64,
    pub attempt: u16,
    pub kind: GitOperationKind,
}

pub struct GitAuthorizationClaim {
    pub lease: GitLease,
    pub binding: CredentialBinding,
    pub envelope: EncryptedCredential,
    pub github_user_id: GitHubUserId,
    pub expected_account_id: Option<i64>,
}

/// Constructed only after the application has validated the full provider
/// snapshot and the actor's separate repository administration authority.
pub struct AuthorizedInstallation {
    pub(super) account_id: i64,
    pub(super) account_name: String,
    pub(super) repositories: Vec<InstalledRepository>,
    pub(super) permissions: Vec<PermissionRequirement>,
}
impl AuthorizedInstallation {
    #[must_use]
    pub const fn account_id(&self) -> i64 {
        self.account_id
    }
    #[must_use]
    pub fn account_name(&self) -> &str {
        &self.account_name
    }
    #[must_use]
    pub fn repositories(&self) -> &[InstalledRepository] {
        &self.repositories
    }
    #[must_use]
    pub fn permissions(&self) -> &[PermissionRequirement] {
        &self.permissions
    }
}

pub enum GitAuthorizationOutcome {
    Verified(AuthorizedInstallation),
    Failed(GitHealthCode),
}
pub struct GitCheckOutcome {
    pub(super) health: GitHealthCode,
    pub(super) repository: Option<InstalledRepository>,
    pub(super) permissions: Vec<PermissionRequirement>,
    pub(super) missing_permissions: Vec<PermissionRequirement>,
    pub(super) retry_seconds: Option<u32>,
    pub(super) invalidate_repository: bool,
}
pub struct GitCheckResultParts {
    pub health: GitHealthCode,
    pub repository: Option<InstalledRepository>,
    pub permissions: Vec<PermissionRequirement>,
    pub missing_permissions: Vec<PermissionRequirement>,
    pub retry_seconds: Option<u32>,
    pub invalidate_repository: bool,
}
impl GitCheckOutcome {
    #[must_use]
    pub fn operation_state(&self) -> ConnectionOperationState {
        if self.retry_seconds.is_some() {
            ConnectionOperationState::Pending
        } else if self.health == GitHealthCode::Ready
            || (self.health == GitHealthCode::Unchecked && self.repository.is_some())
        {
            ConnectionOperationState::Succeeded
        } else {
            ConnectionOperationState::Failed
        }
    }

    #[must_use]
    pub fn into_parts(self) -> GitCheckResultParts {
        GitCheckResultParts {
            health: self.health,
            repository: self.repository,
            permissions: self.permissions,
            missing_permissions: self.missing_permissions,
            retry_seconds: self.retry_seconds,
            invalidate_repository: self.invalidate_repository,
        }
    }
}

pub const MAX_PENDING_GIT_OPERATIONS: i64 = 4;
pub const GIT_AUTHORIZATION_SECONDS: i64 = 600;

/// Bind each provider request to the authority, installation and operation that
/// admitted it. Routing identifiers alone never authorize a repository.
/// # Errors
/// Rejects a different tenant, connection, installation, operation or repository.
pub fn validate_request_binding(
    authority: &ConnectionAuthority,
    lease: &GitLease,
    scope: &ResourceScope,
    target: &InstallationRequestTarget,
) -> Result<(), TenancyFailure> {
    let target_matches = match (lease.kind, target) {
        (GitOperationKind::Authorization, InstallationRequestTarget::VerifyInstallation) => true,
        (
            GitOperationKind::RepositoryInspection(id),
            InstallationRequestTarget::InspectRepository(repository),
        ) => repository.as_str() == id.to_string(),
        _ => false,
    };
    if !target_matches
        || scope.organization_id != authority.organization_id()?
        || scope.connection_id != lease.connection_id
        || scope.namespace.as_str() != lease.installation_id.to_string()
    {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(())
}
/// # Errors
/// Validates normalized public inputs and the closed protocol-envelope format.
pub fn validate_authorization_request(
    command: &CreateGitAuthorization,
) -> Result<(), TenancyFailure> {
    if command.app_id <= 0
        || command.envelope.algorithm != "AES-256-GCM"
        || command.envelope.nonce.len() != 12
        || command.envelope.ciphertext.len() != 146
    {
        return Err(TenancyFailure::InvalidInput);
    }
    if let GitAuthorizationMode::Connect {
        installation_id,
        display_name,
        ..
    } = &command.mode
        && (*installation_id <= 0
            || display_name.trim() != display_name
            || display_name.is_empty()
            || display_name.len() > 128
            || display_name.chars().any(char::is_control))
    {
        return Err(TenancyFailure::InvalidInput);
    }
    Ok(())
}
/// # Errors
/// Bounds concurrent durable work independently of transport or database code.
pub fn admit_operation(pending: i64) -> Result<(), TenancyFailure> {
    if !(0..MAX_PENDING_GIT_OPERATIONS).contains(&pending) {
        return Err(TenancyFailure::InvalidTransition);
    }
    Ok(())
}
/// # Errors
/// Uses the database-observed timestamp supplied by the persistence transaction.
pub fn authorization_expiry(observed: UtcTimestamp) -> Result<UtcTimestamp, TenancyFailure> {
    let micros = observed
        .unix_timestamp_micros()
        .checked_add(i128::from(GIT_AUTHORIZATION_SECONDS) * 1_000_000)
        .ok_or(TenancyFailure::Internal)?;
    UtcTimestamp::from_unix_timestamp_micros(
        i64::try_from(micros).map_err(|_| TenancyFailure::Internal)?,
    )
    .map_err(|_| TenancyFailure::Internal)
}

/// All methods recheck current Owner or separately audited scoped administrator
/// authority. No method exposes a pool, plaintext provider credential or global
/// installation directory. Each lease is checked against durable current state.
pub trait GitConnectionRepository: Send + Sync {
    fn authorization_material(
        &self,
        authority: ConnectionAuthority,
        connection: ProviderConnectionId,
        attempt: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<(CredentialBinding, EncryptedCredential), TenancyFailure>>;
    fn start_authorization(
        &self,
        authority: ConnectionAuthority,
        command: CreateGitAuthorization,
    ) -> BoxFuture<'_, Result<(GitConnectionRecord, GitOperationRecord), TenancyFailure>>;
    fn claim_authorization(
        &self,
        authority: ConnectionAuthority,
        connection: ProviderConnectionId,
        attempt: ConnectionOperationId,
        hashes: GitProtocolHashes,
    ) -> BoxFuture<'_, Result<GitAuthorizationClaim, TenancyFailure>>;
    fn finish_authorization(
        &self,
        authority: ConnectionAuthority,
        lease: GitLease,
        outcome: GitAuthorizationOutcome,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
    fn list(
        &self,
        authority: ConnectionAuthority,
        after: Option<ProviderConnectionId>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<GitConnectionRecord>, TenancyFailure>>;
    fn read(
        &self,
        authority: ConnectionAuthority,
        connection: ProviderConnectionId,
    ) -> BoxFuture<'_, Result<GitConnectionRecord, TenancyFailure>>;
    fn repositories(
        &self,
        authority: ConnectionAuthority,
        connection: ProviderConnectionId,
        after: Option<i64>,
        limit: u16,
        expected: Option<Revision>,
    ) -> BoxFuture<'_, Result<GitRepositoryPage, TenancyFailure>>;
    fn remove(
        &self,
        authority: ConnectionAuthority,
        connection: ProviderConnectionId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
    fn operation(
        &self,
        authority: ConnectionAuthority,
        connection: ProviderConnectionId,
        operation: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<GitOperationRecord, TenancyFailure>>;
    fn request_check(
        &self,
        authority: ConnectionAuthority,
        connection: ProviderConnectionId,
        repository_id: i64,
        expected: Revision,
        idempotency: IdempotencyInput,
    ) -> BoxFuture<'_, Result<GitOperationRecord, TenancyFailure>>;
    fn claim_check(
        &self,
        authority: ConnectionAuthority,
        connection: ProviderConnectionId,
        operation: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<Option<GitLease>, TenancyFailure>>;
    fn finish_check(
        &self,
        authority: ConnectionAuthority,
        lease: GitLease,
        outcome: GitCheckOutcome,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
    fn recheck<'a>(
        &'a self,
        authority: ConnectionAuthority,
        lease: GitLease,
        scope: &'a ResourceScope,
        target: &'a InstallationRequestTarget,
    ) -> BoxFuture<'a, Result<(), TenancyFailure>>;
    fn admit<'a>(
        &'a self,
        authority: ConnectionAuthority,
        lease: GitLease,
        scope: &'a ResourceScope,
        target: &'a InstallationRequestTarget,
        policy: RatePolicy,
    ) -> BoxFuture<'a, Result<Admission, TenancyFailure>>;
    fn observe(
        &self,
        authority: ConnectionAuthority,
        lease: GitLease,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProtocolSecret;
    #[test]
    fn admission_is_bounded_and_protocol_expiry_uses_observed_time() {
        for pending in 0..MAX_PENDING_GIT_OPERATIONS {
            assert_eq!(admit_operation(pending), Ok(()));
        }
        for pending in [-1, MAX_PENDING_GIT_OPERATIONS, i64::MAX] {
            assert!(admit_operation(pending).is_err());
        }
        let observed = UtcTimestamp::from_unix_timestamp_micros(1_000_000).unwrap();
        assert_eq!(
            authorization_expiry(observed)
                .unwrap()
                .unix_timestamp_micros(),
            601_000_000
        );
    }

    #[test]
    fn provider_admission_binds_tenant_installation_operation_and_repository() {
        use crate::ports::providers::ExternalId;
        use crate::{
            AuthenticatedUserContext, MembershipAuthorization, authorize_organization_member,
            authorize_organization_owner,
        };
        use linex_domain::{
            CorrelationId, MembershipId, OrganizationId, OrganizationRole, OrganizationState,
            UserId,
        };
        let org = OrganizationId::generate();
        let actor = UserId::generate();
        let member = authorize_organization_member(
            AuthenticatedUserContext::from_authenticated_session(actor, CorrelationId::generate()),
            org,
            MembershipAuthorization {
                user_id: actor,
                organization_id: org,
                membership_id: MembershipId::generate(),
                role: OrganizationRole::Owner,
                organization_state: OrganizationState::Active,
            },
        )
        .unwrap();
        let authority = ConnectionAuthority::Owner(authorize_organization_owner(member).unwrap());
        let mut lease = GitLease {
            operation_id: ConnectionOperationId::generate(),
            connection_id: ProviderConnectionId::generate(),
            installation_id: 123,
            app_id: 7,
            github_user_id: 88,
            connection_revision: Revision::new(1).unwrap(),
            generation: 0,
            fence: 1,
            attempt: 1,
            kind: GitOperationKind::Authorization,
        };
        let scope = ResourceScope {
            organization_id: org,
            connection_id: lease.connection_id,
            namespace: ExternalId::new("123").unwrap(),
        };
        let verify = InstallationRequestTarget::VerifyInstallation;
        let inspect = InstallationRequestTarget::InspectRepository(ExternalId::new("456").unwrap());
        assert_eq!(
            validate_request_binding(&authority, &lease, &scope, &verify),
            Ok(())
        );
        assert_eq!(
            validate_request_binding(&authority, &lease, &scope, &inspect),
            Err(TenancyFailure::Forbidden)
        );
        lease.kind = GitOperationKind::RepositoryInspection(456);
        assert_eq!(
            validate_request_binding(&authority, &lease, &scope, &inspect),
            Ok(())
        );
        assert_eq!(
            validate_request_binding(&authority, &lease, &scope, &verify),
            Err(TenancyFailure::Forbidden)
        );
        for foreign in [
            ResourceScope {
                organization_id: OrganizationId::generate(),
                ..scope.clone()
            },
            ResourceScope {
                connection_id: ProviderConnectionId::generate(),
                ..scope.clone()
            },
            ResourceScope {
                namespace: ExternalId::new("124").unwrap(),
                ..scope.clone()
            },
        ] {
            assert_eq!(
                validate_request_binding(&authority, &lease, &foreign, &inspect),
                Err(TenancyFailure::Forbidden)
            );
        }
        let guessed = InstallationRequestTarget::InspectRepository(ExternalId::new("457").unwrap());
        assert_eq!(
            validate_request_binding(&authority, &lease, &scope, &guessed),
            Err(TenancyFailure::Forbidden)
        );
    }
    #[test]
    fn encrypted_browser_material_has_a_bounded_versioned_nonreflecting_format() {
        let material = GitProtocolMaterial::new(
            ProtocolSecret::new(vec![b'A'; 43]),
            ProtocolSecret::new(vec![b'E'; 43]),
            ProtocolSecret::new(vec![b'I'; 43]),
        )
        .unwrap();
        let encoded = material.encode();
        assert_eq!(encoded.expose().len(), 130);
        let decoded = GitProtocolMaterial::decode(&encoded).unwrap();
        assert_eq!(decoded.verifier().expose(), material.verifier().expose());
        assert_eq!(decoded.state().expose(), material.state().expose());
        assert_eq!(
            decoded.browser_binding().expose(),
            material.browser_binding().expose()
        );
        for malformed in [vec![], vec![0; 130], vec![1; 129], vec![1; 131]] {
            assert!(GitProtocolMaterial::decode(&ProtocolSecret::new(malformed)).is_err());
        }
        let mut invalid = encoded.expose().to_vec();
        invalid[43] = b'B';
        assert!(GitProtocolMaterial::decode(&ProtocolSecret::new(invalid)).is_err());
        assert!(!format!("{material:?} {encoded:?}").contains(&"A".repeat(43)));
    }
}
