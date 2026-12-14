//! Purpose-scoped App consent for choosing an installation. Candidates are
//! advisory routing information and cannot authorize a connection.
use std::{collections::BTreeSet, sync::Arc};

use linex_domain::{
    ConnectionOperationId, CredentialVersionId, ProviderConnectionId, UtcTimestamp,
};

use super::{
    service::{GitConnectionService, UrlOnly, failure, map_failure, tenant_context},
    state::{GitHealthCode, GitProtocolHashes, GitProtocolMaterial},
};
use crate::{
    BoxFuture, IdempotencyInput, ProtocolSecret, TenancyFailure, TenantContext,
    connections::{
        ConnectionAuthority, ConnectionOperationState, CredentialBinding, CredentialType,
        EncryptedCredential,
        limiter::{Admission, RatePolicy, Reservation},
    },
    ports::providers::{
        FailureKind, GitInstallationDiscoveryAccess, InstallationAuthorization,
        InstallationCandidate, InstallationDiscoveryScope, ProviderFailure, RateObservation,
    },
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveryCandidate {
    pub installation_id: i64,
    pub account_name: String,
}

pub struct GitDiscoveryRecord {
    pub id: ConnectionOperationId,
    pub state: ConnectionOperationState,
    pub health: GitHealthCode,
    pub expires_at: UtcTimestamp,
    pub candidates: Vec<DiscoveryCandidate>,
}

pub struct StartGitDiscovery {
    pub id: ConnectionOperationId,
    pub app_id: u64,
    pub material_version: CredentialVersionId,
    pub envelope: EncryptedCredential,
    pub hashes: GitProtocolHashes,
    pub idempotency: IdempotencyInput,
}

#[derive(Clone, Copy)]
pub struct GitDiscoveryLease {
    pub scope: InstallationDiscoveryScope,
    pub fence: i64,
}

pub struct GitDiscoveryClaim {
    pub lease: GitDiscoveryLease,
    pub binding: CredentialBinding,
    pub envelope: EncryptedCredential,
}

pub enum GitDiscoveryOutcome {
    Verified(Vec<DiscoveryCandidate>),
    Failed(GitHealthCode),
}

/// The persistence adapter serializes claim, expiry and rate reservations under
/// the current tenant/actor authorization. There is no provider I/O in a transaction.
pub trait GitDiscoveryRepository: Send + Sync {
    fn start(
        &self,
        authority: ConnectionAuthority,
        command: StartGitDiscovery,
    ) -> BoxFuture<'_, Result<GitDiscoveryRecord, TenancyFailure>>;
    fn material(
        &self,
        authority: ConnectionAuthority,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<(CredentialBinding, EncryptedCredential), TenancyFailure>>;
    fn read(
        &self,
        authority: ConnectionAuthority,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<GitDiscoveryRecord, TenancyFailure>>;
    fn claim(
        &self,
        authority: ConnectionAuthority,
        id: ConnectionOperationId,
        hashes: GitProtocolHashes,
    ) -> BoxFuture<'_, Result<GitDiscoveryClaim, TenancyFailure>>;
    fn finish(
        &self,
        authority: ConnectionAuthority,
        lease: GitDiscoveryLease,
        outcome: GitDiscoveryOutcome,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
    fn admit(
        &self,
        authority: ConnectionAuthority,
        lease: GitDiscoveryLease,
        policy: RatePolicy,
    ) -> BoxFuture<'_, Result<Admission, TenancyFailure>>;
    fn recheck(
        &self,
        authority: ConnectionAuthority,
        lease: GitDiscoveryLease,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
    fn observe(
        &self,
        authority: ConnectionAuthority,
        lease: GitDiscoveryLease,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}

pub struct GitDiscoveryService {
    pub connections: Arc<GitConnectionService>,
    pub repository: Arc<dyn GitDiscoveryRepository>,
}

impl GitDiscoveryService {
    /// This short-lived browser proof belongs to an attempt, before a provider
    /// connection exists. The distinct credential discriminator prevents
    /// substitution with ordinary App authorization envelopes.
    /// # Errors
    /// Rejects inconsistent tenant or record identifiers.
    pub fn binding(
        authority: &ConnectionAuthority,
        id: ConnectionOperationId,
        version: CredentialVersionId,
    ) -> Result<CredentialBinding, TenancyFailure> {
        Ok(CredentialBinding {
            organization_id: authority.organization_id()?,
            connection_id: ProviderConnectionId::from_uuid(id.as_uuid())
                .map_err(|_| TenancyFailure::Internal)?,
            version_id: version,
            credential_type: CredentialType::GitAppDiscoveryMaterial,
        })
    }

    /// # Errors
    /// The caller can observe persistence or authority revocation failures.
    pub async fn finish_claimed(
        &self,
        authority: ConnectionAuthority,
        claim: GitDiscoveryClaim,
        code: ProtocolSecret,
    ) -> Result<(), TenancyFailure> {
        let scope = claim.lease.scope;
        if scope.organization_id != authority.organization_id()?
            || claim.binding
                != Self::binding(&authority, scope.attempt_id, claim.binding.version_id)?
        {
            return Err(TenancyFailure::Forbidden);
        }
        let outcome = if i64::try_from(scope.app_id).ok() == Some(self.connections.app_id) {
            let session = DiscoverySession {
                service: self,
                authority: &authority,
                lease: claim.lease,
            };
            let material = self
                .connections
                .encryption
                .decrypt(claim.binding, &claim.envelope)
                .map_err(|_| TenancyFailure::Unavailable)
                .and_then(|material| GitProtocolMaterial::decode(&material));
            match (material, self.connections.factory.create(Arc::new(UrlOnly))) {
                (Ok(material), Ok(provider)) => {
                    let result = provider
                        .discover_installations(
                            tenant_context(&authority)?,
                            scope,
                            InstallationAuthorization {
                                expected_actor: scope.actor,
                                code,
                                pkce_verifier: material.into_verifier(),
                                callback_url: self.connections.callback_url.clone(),
                            },
                            &session,
                        )
                        .await;
                    match result {
                        Ok(observed) => match normalize_candidates(observed.value) {
                            Ok(candidates) => GitDiscoveryOutcome::Verified(candidates),
                            Err(_) => GitDiscoveryOutcome::Failed(GitHealthCode::InvalidResponse),
                        },
                        Err(error) => {
                            GitDiscoveryOutcome::Failed(GitHealthCode::from_failure(error.kind))
                        }
                    }
                }
                _ => GitDiscoveryOutcome::Failed(GitHealthCode::Unavailable),
            }
        } else {
            GitDiscoveryOutcome::Failed(GitHealthCode::VerificationRequired)
        };
        self.repository
            .finish(authority, claim.lease, outcome)
            .await
    }
}

fn normalize_candidates(
    candidates: Vec<InstallationCandidate>,
) -> Result<Vec<DiscoveryCandidate>, TenancyFailure> {
    if candidates.len() > 1000 {
        return Err(TenancyFailure::InvalidInput);
    }
    let mut seen = BTreeSet::new();
    let mut normalized = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let id = candidate.installation_id.as_str();
        let installation_id = id
            .parse::<i64>()
            .map_err(|_| TenancyFailure::InvalidInput)?;
        let name = candidate.account_name.as_str();
        if installation_id <= 0
            || installation_id.to_string() != id
            || !seen.insert(installation_id)
            || name.is_empty()
            || name.len() > 128
            || name.chars().any(char::is_control)
        {
            return Err(TenancyFailure::InvalidInput);
        }
        normalized.push(DiscoveryCandidate {
            installation_id,
            account_name: name.to_owned(),
        });
    }
    normalized.sort_by_key(|candidate| candidate.installation_id);
    Ok(normalized)
}

struct DiscoverySession<'a> {
    service: &'a GitDiscoveryService,
    authority: &'a ConnectionAuthority,
    lease: GitDiscoveryLease,
}

impl DiscoverySession<'_> {
    fn validate(
        &self,
        context: TenantContext,
        scope: InstallationDiscoveryScope,
    ) -> Result<(), ProviderFailure> {
        let expected = tenant_context(self.authority).map_err(map_failure)?;
        if scope != self.lease.scope
            || expected.organization_id() != scope.organization_id
            || context.organization_id() != expected.organization_id()
            || context.actor() != expected.actor()
        {
            return Err(failure(FailureKind::Denied));
        }
        Ok(())
    }
}

impl GitInstallationDiscoveryAccess for DiscoverySession<'_> {
    fn authorize(
        &self,
        context: TenantContext,
        scope: InstallationDiscoveryScope,
    ) -> BoxFuture<'_, Result<Reservation, ProviderFailure>> {
        Box::pin(async move {
            self.validate(context, scope)?;
            match self
                .service
                .repository
                .admit(
                    self.authority.clone(),
                    self.lease,
                    self.service.connections.policy,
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

    fn recheck(
        &self,
        context: TenantContext,
        scope: InstallationDiscoveryScope,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        Box::pin(async move {
            self.validate(context, scope)?;
            self.service
                .repository
                .recheck(self.authority.clone(), self.lease)
                .await
                .map_err(map_failure)
        })
    }

    fn observe(
        &self,
        scope: InstallationDiscoveryScope,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        Box::pin(async move {
            if scope != self.lease.scope {
                return Err(failure(FailureKind::Denied));
            }
            self.service
                .repository
                .observe(
                    self.authority.clone(),
                    self.lease,
                    reservation,
                    rate,
                    throttled,
                )
                .await
                .map_err(map_failure)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::providers::{ExternalId, UntrustedText};

    fn candidate(id: &str, name: &str) -> InstallationCandidate {
        InstallationCandidate {
            installation_id: ExternalId::new(id).unwrap(),
            account_name: UntrustedText::new(name).unwrap(),
        }
    }

    #[test]
    fn discovery_choices_keep_exact_ids_and_allow_duplicate_display_names() {
        let options = normalize_candidates(vec![
            candidate("9007199254740993", "Shared"),
            candidate("9007199254740992", "Shared"),
        ])
        .unwrap();
        assert_eq!(
            options,
            vec![
                DiscoveryCandidate {
                    installation_id: 9_007_199_254_740_992,
                    account_name: "Shared".into(),
                },
                DiscoveryCandidate {
                    installation_id: 9_007_199_254_740_993,
                    account_name: "Shared".into(),
                },
            ]
        );
    }

    #[test]
    fn discovery_choices_reject_duplicate_and_noncanonical_ids() {
        assert!(normalize_candidates(vec![candidate("0", "Account")]).is_err());
        assert!(normalize_candidates(vec![candidate("0123", "Account")]).is_err());
        assert!(
            normalize_candidates(vec![candidate("123", "One"), candidate("123", "Two")]).is_err()
        );
    }
}
