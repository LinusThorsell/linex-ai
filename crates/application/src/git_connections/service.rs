//! Application-owned ownership, readiness, retry and current-authority policy.
#[cfg(test)]
mod tests;
use super::{
    RepositoryReadinessFailure, authorized_repository_selection, repository_readiness,
    state::{
        AuthorizedInstallation, GitAuthorizationClaim, GitAuthorizationOutcome, GitCheckOutcome,
        GitConnectionRepository, GitHealthCode, GitLease, GitOperationKind, GitProtocolHashes,
        GitProtocolMaterial,
    },
};
use crate::{
    BoxFuture, ProtocolSecret, SecureRandom, TenancyFailure, TenantContext,
    connections::{
        ConnectionAuthority, CredentialEncryption,
        limiter::{Admission, RatePolicy, Reservation},
        service::retry_delay,
    },
    ports::providers::{
        EffectCertainty, ExternalId, FailureKind, GitInstallationAccess, GitInstallationProvider,
        InstallationAuthorization, InstallationRequestTarget, InstallationSnapshot, Observation,
        Operation, ProviderFailure, ProviderKind, ProviderMetadata, ProviderResult,
        RateObservation, RepositoryInspection, Resource, ResourceScope,
    },
};
use linex_domain::{Actor, ConnectionOperationId, ProviderConnectionId};
use std::{collections::BTreeSet, sync::Arc};

pub trait GitInstallationFactory: Send + Sync {
    /// # Errors
    /// Fails safely if platform configuration cannot construct the App adapter.
    fn create(
        &self,
        access: Arc<dyn GitInstallationAccess>,
    ) -> Result<Arc<dyn GitInstallationProvider>, ProviderFailure>;
}

pub struct GitConnectionService {
    pub app_id: i64,
    pub repository: Arc<dyn GitConnectionRepository>,
    pub factory: Arc<dyn GitInstallationFactory>,
    pub encryption: Arc<dyn CredentialEncryption>,
    pub policy: RatePolicy,
    pub random: Arc<dyn SecureRandom>,
    pub callback_url: String,
}
impl GitConnectionService {
    /// Construct a browser URL with an access gate that cannot issue a request.
    /// # Errors
    /// Invalid platform configuration or protocol material fails closed.
    pub fn authorization_url(
        &self,
        material: &GitProtocolMaterial,
        challenge: &str,
    ) -> Result<String, TenancyFailure> {
        self.factory
            .create(Arc::new(UrlOnly))
            .and_then(|provider| {
                provider.installation_authorization_url(
                    material.state(),
                    challenge,
                    &self.callback_url,
                )
            })
            .map_err(|_| TenancyFailure::Unavailable)
    }
    /// Claims the one-time browser proof before exchanging the provider code.
    /// Provider tokens never leave the adapter or become resumable state.
    /// # Errors
    /// A failed/expired/revoked attempt requires a new authorization flow.
    pub async fn complete_authorization(
        self: Arc<Self>,
        authority: ConnectionAuthority,
        connection: ProviderConnectionId,
        attempt: ConnectionOperationId,
        hashes: GitProtocolHashes,
        code: ProtocolSecret,
    ) -> Result<(), TenancyFailure> {
        let claim = self
            .repository
            .claim_authorization(authority.clone(), connection, attempt, hashes)
            .await?;
        self.finish_claimed_authorization(authority, claim, code)
            .await
    }

    /// Executes the bounded provider portion after the HTTP callback has
    /// durably consumed the one-time browser proof. A lost process cannot reuse
    /// the code: the expired lease requires a new authorization attempt.
    /// # Errors
    /// Every outbound request and final write recheck the current durable lease.
    pub async fn finish_claimed_authorization(
        self: Arc<Self>,
        authority: ConnectionAuthority,
        claim: GitAuthorizationClaim,
        code: ProtocolSecret,
    ) -> Result<(), TenancyFailure> {
        if claim.lease.app_id != self.app_id {
            return self
                .repository
                .finish_authorization(
                    authority,
                    claim.lease,
                    GitAuthorizationOutcome::Failed(GitHealthCode::VerificationRequired),
                )
                .await;
        }
        let scope = resource_scope(&authority, &claim.lease)?;
        let access = Arc::new(Session {
            service: self.clone(),
            authority: authority.clone(),
            lease: claim.lease.clone(),
        });
        let result = match (
            self.encryption
                .decrypt(claim.binding, &claim.envelope)
                .and_then(|material| {
                    GitProtocolMaterial::decode(&material)
                        .map(GitProtocolMaterial::into_verifier)
                        .map_err(|_| crate::connections::EncryptionFailure)
                }),
            self.factory.create(access),
        ) {
            (Ok(verifier), Ok(provider)) => {
                provider
                    .verify_installation(
                        tenant_context(&authority)?,
                        &scope,
                        InstallationAuthorization {
                            expected_actor: claim.github_user_id,
                            code,
                            pkce_verifier: verifier,
                            callback_url: self.callback_url.clone(),
                        },
                    )
                    .await
            }
            _ => Err(failure(FailureKind::Permanent)),
        };
        let outcome = match result {
            Ok(observation) => match validate_snapshot(observation.value, &scope) {
                Ok(installation)
                    if claim
                        .expected_account_id
                        .is_none_or(|id| id == installation.account_id()) =>
                {
                    GitAuthorizationOutcome::Verified(installation)
                }
                Err(TenancyFailure::Forbidden) => {
                    GitAuthorizationOutcome::Failed(GitHealthCode::Forbidden)
                }
                Ok(_) | Err(_) => GitAuthorizationOutcome::Failed(GitHealthCode::InvalidResponse),
            },
            Err(error) => GitAuthorizationOutcome::Failed(GitHealthCode::from_failure(error.kind)),
        };
        self.repository
            .finish_authorization(authority, claim.lease, outcome)
            .await
    }

    /// One bounded attempt, resumed by an authorized poll after durable expiry.
    /// # Errors
    /// Rejects current-authority, binding, persistence or random-source failures.
    pub async fn run_check(
        self: Arc<Self>,
        authority: ConnectionAuthority,
        connection: ProviderConnectionId,
        operation: ConnectionOperationId,
    ) -> Result<(), TenancyFailure> {
        let Some(lease) = self
            .repository
            .claim_check(authority.clone(), connection, operation)
            .await?
        else {
            return Ok(());
        };
        if lease.app_id != self.app_id {
            return self
                .repository
                .finish_check(
                    authority,
                    lease,
                    GitCheckOutcome {
                        health: GitHealthCode::VerificationRequired,
                        repository: None,
                        permissions: Vec::new(),
                        missing_permissions: Vec::new(),
                        retry_seconds: None,
                        invalidate_repository: true,
                    },
                )
                .await;
        }
        let GitOperationKind::RepositoryInspection(id) = lease.kind else {
            return Err(TenancyFailure::InvalidInput);
        };
        let repository = Resource {
            scope: resource_scope(&authority, &lease)?,
            id: ExternalId::new(id.to_string()).map_err(|_| TenancyFailure::Internal)?,
        };
        let access = Arc::new(Session {
            service: self.clone(),
            authority: authority.clone(),
            lease: lease.clone(),
        });
        let result = match self.factory.create(access) {
            Ok(provider) => {
                provider
                    .inspect_repository(tenant_context(&authority)?, &repository)
                    .await
            }
            Err(error) => Err(error),
        };
        let outcome = check_outcome(result, &repository, lease.attempt, self.random.as_ref())?;
        self.repository
            .finish_check(authority, lease, outcome)
            .await
    }
}

pub(super) struct UrlOnly;
impl GitInstallationAccess for UrlOnly {
    fn authorize<'a>(
        &'a self,
        _: TenantContext,
        _: &'a ResourceScope,
        _: &'a InstallationRequestTarget,
    ) -> BoxFuture<'a, Result<Reservation, ProviderFailure>> {
        Box::pin(async { Err(failure(FailureKind::Denied)) })
    }
    fn recheck<'a>(
        &'a self,
        _: TenantContext,
        _: &'a ResourceScope,
        _: &'a InstallationRequestTarget,
    ) -> BoxFuture<'a, Result<(), ProviderFailure>> {
        Box::pin(async { Err(failure(FailureKind::Denied)) })
    }
    fn observe(
        &self,
        _: Reservation,
        _: RateObservation,
        _: bool,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        Box::pin(async { Err(failure(FailureKind::Denied)) })
    }
}

pub(super) fn tenant_context(
    authority: &ConnectionAuthority,
) -> Result<TenantContext, TenancyFailure> {
    Ok(TenantContext::new(
        authority.organization_id()?,
        Actor::User(authority.actor()),
        authority.correlation_id(),
    ))
}
fn resource_scope(
    authority: &ConnectionAuthority,
    lease: &GitLease,
) -> Result<ResourceScope, TenancyFailure> {
    if lease.installation_id <= 0 {
        return Err(TenancyFailure::Internal);
    }
    Ok(ResourceScope {
        organization_id: authority.organization_id()?,
        connection_id: lease.connection_id,
        namespace: ExternalId::new(lease.installation_id.to_string())
            .map_err(|_| TenancyFailure::Internal)?,
    })
}

fn validate_snapshot(
    snapshot: InstallationSnapshot,
    expected: &ResourceScope,
) -> Result<AuthorizedInstallation, TenancyFailure> {
    if snapshot.scope != *expected
        || snapshot.repositories.len() > 1000
        || snapshot.account_name.as_str().len() > 128
        || snapshot.account_name.as_str().chars().any(char::is_control)
    {
        return Err(TenancyFailure::InvalidInput);
    }
    let account_id = positive_id(snapshot.account_id.as_str())?;
    let permissions: BTreeSet<_> = snapshot
        .permissions
        .iter()
        .map(|permission| permission.permission)
        .collect();
    if permissions.len() != snapshot.permissions.len() || permissions.len() > 8 {
        return Err(TenancyFailure::InvalidInput);
    }
    let mut seen = BTreeSet::new();
    for selection in &snapshot.repositories {
        let repository = &selection.repository;
        if repository.resource.scope != *expected
            || !seen.insert(positive_id(repository.resource.id.as_str())?)
            || repository.display_name.as_str().len() > 256
            || repository
                .display_name
                .as_str()
                .chars()
                .any(char::is_control)
            || repository
                .default_ref
                .as_ref()
                .is_some_and(|v| v.as_str().chars().any(char::is_control))
        {
            return Err(TenancyFailure::InvalidInput);
        }
    }
    Ok(AuthorizedInstallation {
        account_id,
        account_name: snapshot.account_name.as_str().to_owned(),
        repositories: authorized_repository_selection(&snapshot)?,
        permissions: snapshot.permissions,
    })
}
fn positive_id(value: &str) -> Result<i64, TenancyFailure> {
    let id: i64 = value.parse().map_err(|_| TenancyFailure::InvalidInput)?;
    if id <= 0 || id.to_string() != value {
        return Err(TenancyFailure::InvalidInput);
    }
    Ok(id)
}

fn check_outcome(
    result: ProviderResult<RepositoryInspection>,
    expected: &Resource,
    attempt: u16,
    random: &dyn SecureRandom,
) -> Result<GitCheckOutcome, TenancyFailure> {
    match result {
        Ok(Observation { value, .. }) if value.repository.resource == *expected => {
            let (health, missing_permissions) = match repository_readiness(
                &value.repository,
                &value.permissions,
                false,
                value.initialized,
            ) {
                Ok(()) => (GitHealthCode::Ready, Vec::new()),
                Err(RepositoryReadinessFailure::MissingPermissions(missing)) => {
                    (GitHealthCode::PermissionMissing, missing)
                }
                Err(RepositoryReadinessFailure::Archived) => (GitHealthCode::Archived, Vec::new()),
                Err(RepositoryReadinessFailure::Disabled) => (GitHealthCode::Disabled, Vec::new()),
                Err(RepositoryReadinessFailure::InitializationUnknown) => {
                    (GitHealthCode::Unchecked, Vec::new())
                }
                Err(RepositoryReadinessFailure::Empty) => (GitHealthCode::Empty, Vec::new()),
            };
            Ok(GitCheckOutcome {
                health,
                repository: Some(value.repository),
                permissions: value.permissions,
                missing_permissions,
                retry_seconds: None,
                invalidate_repository: false,
            })
        }
        Ok(_) => Ok(GitCheckOutcome {
            health: GitHealthCode::InvalidResponse,
            repository: None,
            permissions: Vec::new(),
            missing_permissions: Vec::new(),
            retry_seconds: None,
            invalidate_repository: false,
        }),
        Err(error) => Ok(GitCheckOutcome {
            health: GitHealthCode::from_failure(error.kind),
            repository: None,
            permissions: Vec::new(),
            missing_permissions: Vec::new(),
            retry_seconds: retry_delay(error.kind, &error.metadata.rate, attempt, random)?,
            invalidate_repository: matches!(error.kind, FailureKind::Denied | FailureKind::Missing),
        }),
    }
}

struct Session {
    service: Arc<GitConnectionService>,
    authority: ConnectionAuthority,
    lease: GitLease,
}
impl Session {
    fn validate(
        &self,
        context: TenantContext,
        scope: &ResourceScope,
        target: &InstallationRequestTarget,
    ) -> Result<(), ProviderFailure> {
        let expected = resource_scope(&self.authority, &self.lease).map_err(map_failure)?;
        if self.lease.app_id != self.service.app_id {
            return Err(failure(FailureKind::Denied));
        }
        let target_matches = match (&self.lease.kind, target) {
            (GitOperationKind::Authorization, InstallationRequestTarget::VerifyInstallation) => {
                true
            }
            (
                GitOperationKind::RepositoryInspection(id),
                InstallationRequestTarget::InspectRepository(actual),
            ) => actual.as_str() == id.to_string(),
            _ => false,
        };
        if *scope != expected
            || context.organization_id() != expected.organization_id
            || context.actor() != Actor::User(self.authority.actor())
            || !target_matches
        {
            return Err(failure(FailureKind::Denied));
        }
        Ok(())
    }
}
impl GitInstallationAccess for Session {
    fn authorize<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        target: &'a InstallationRequestTarget,
    ) -> BoxFuture<'a, Result<Reservation, ProviderFailure>> {
        Box::pin(async move {
            self.validate(context, scope, target)?;
            match self
                .service
                .repository
                .admit(
                    self.authority.clone(),
                    self.lease.clone(),
                    scope,
                    target,
                    self.service.policy,
                )
                .await
                .map_err(map_failure)?
            {
                Admission::Reserved(reservation) => Ok(reservation),
                Admission::WaitUntil(reset) => {
                    let mut error = failure(FailureKind::Throttled);
                    error.metadata.rate.reset_at = Some(reset);
                    Err(error)
                }
            }
        })
    }
    fn recheck<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        target: &'a InstallationRequestTarget,
    ) -> BoxFuture<'a, Result<(), ProviderFailure>> {
        Box::pin(async move {
            self.validate(context, scope, target)?;
            self.service
                .repository
                .recheck(self.authority.clone(), self.lease.clone(), scope, target)
                .await
                .map_err(map_failure)
        })
    }
    fn observe(
        &self,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        Box::pin(async move {
            self.service
                .repository
                .observe(
                    self.authority.clone(),
                    self.lease.clone(),
                    reservation,
                    rate,
                    throttled,
                )
                .await
                .map_err(map_failure)
        })
    }
}
pub(super) fn map_failure(error: TenancyFailure) -> ProviderFailure {
    failure(match error {
        TenancyFailure::Forbidden
        | TenancyFailure::NotFound
        | TenancyFailure::OrganizationSuspended => FailureKind::Denied,
        TenancyFailure::Unavailable => FailureKind::Transient,
        _ => FailureKind::Permanent,
    })
}
pub(super) fn failure(kind: FailureKind) -> ProviderFailure {
    ProviderFailure {
        kind,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(ProviderMetadata {
            provider: ProviderKind::Git,
            operation: Operation::GitInstallationRead,
            request_id: None,
            delivery_id: None,
            action_id: None,
            requested_version: None,
            observed_version: None,
            rate: RateObservation::default(),
        }),
    }
}
