//! Verified lifecycle observations can revoke authority, never establish it.
//!
//! Unverified transport input cannot manufacture the routing authority:
//! ```compile_fail,E0451
//! use linex_application::git_connections::lifecycle::VerifiedGitLifecycle;
//! use linex_domain::CorrelationId;
//! let _ = VerifiedGitLifecycle {
//!     app_id: 7, event: todo!(), payload_hash: [0; 32],
//!     correlation_id: CorrelationId::generate(),
//! };
//! ```
use crate::{
    BoxFuture, TenancyFailure, TenantContext,
    ports::providers::{GitInstallationWebhook, InstallationChange, InstallationEvent},
};
use linex_domain::{Actor, CorrelationId, OrganizationId, ProviderConnectionId, SystemActor};
use std::sync::Arc;

/// Only the signature-verifying service can construct this routing authority.
#[derive(Clone)]
pub struct VerifiedGitLifecycle {
    app_id: i64,
    installation_id: i64,
    account_id: i64,
    event: InstallationEvent,
    payload_hash: [u8; 32],
    correlation_id: CorrelationId,
}
impl VerifiedGitLifecycle {
    #[must_use]
    pub const fn app_id(&self) -> i64 {
        self.app_id
    }
    #[must_use]
    pub const fn installation_id(&self) -> i64 {
        self.installation_id
    }
    #[must_use]
    pub const fn account_id(&self) -> i64 {
        self.account_id
    }
    #[must_use]
    pub const fn event(&self) -> &InstallationEvent {
        &self.event
    }
    #[must_use]
    pub const fn payload_hash(&self) -> &[u8; 32] {
        &self.payload_hash
    }
    #[must_use]
    pub const fn correlation_id(&self) -> CorrelationId {
        self.correlation_id
    }
}
impl core::fmt::Debug for VerifiedGitLifecycle {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("VerifiedGitLifecycle(<redacted>)")
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct GitLifecycleRoute {
    pub organization_id: OrganizationId,
    pub connection_id: ProviderConnectionId,
}

/// Explicit tenant context for a trusted invalidation. It cannot authorize an
/// installation association, positive readiness or provider-token issuance.
#[derive(Clone)]
pub struct GitLifecycleScope {
    context: TenantContext,
    route: GitLifecycleRoute,
    observation: Arc<VerifiedGitLifecycle>,
}
impl GitLifecycleScope {
    #[must_use]
    pub const fn context(&self) -> TenantContext {
        self.context
    }
    #[must_use]
    pub const fn route(&self) -> GitLifecycleRoute {
        self.route
    }
    #[must_use]
    pub fn observation(&self) -> &VerifiedGitLifecycle {
        &self.observation
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GitInvalidation {
    Installation,
    Repositories(Vec<i64>),
    ObserveOnly,
}
/// # Errors
/// Refuses malformed normalized identifiers rather than applying partial input.
pub fn invalidation(change: &InstallationChange) -> Result<GitInvalidation, TenancyFailure> {
    match change {
        InstallationChange::Removed
        | InstallationChange::Suspended
        | InstallationChange::RepositorySelectionInvalid => Ok(GitInvalidation::Installation),
        InstallationChange::RequiresVerification => Ok(GitInvalidation::ObserveOnly),
        InstallationChange::RepositoriesRemoved(repositories) => {
            let mut ids = std::collections::BTreeSet::new();
            for repository in repositories {
                let id: i64 = repository
                    .as_str()
                    .parse()
                    .map_err(|_| TenancyFailure::InvalidInput)?;
                if id <= 0 || id.to_string() != repository.as_str() || !ids.insert(id) {
                    return Err(TenancyFailure::InvalidInput);
                }
            }
            Ok(GitInvalidation::Repositories(ids.into_iter().collect()))
        }
    }
}

pub trait GitLifecycleRepository: Send + Sync {
    fn routes<'a>(
        &'a self,
        observation: &'a VerifiedGitLifecycle,
        after: Option<GitLifecycleRoute>,
    ) -> BoxFuture<'a, Result<crate::Page<GitLifecycleRoute>, TenancyFailure>>;
    fn apply(
        &self,
        scope: GitLifecycleScope,
        invalidation: GitInvalidation,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}

pub struct GitLifecycleService {
    pub app_id: i64,
    pub verifier: Arc<dyn GitInstallationWebhook>,
    pub repository: Arc<dyn GitLifecycleRepository>,
}
impl GitLifecycleService {
    /// Performs local durable invalidation before acknowledging the webhook;
    /// M3.3 creates no external provider effect or collaboration workflow.
    /// Every page and transaction is bounded and every mutation is tenant scoped.
    /// # Errors
    /// Signature/protocol failures share a nondisclosing rejection. A repeated
    /// delivery resumes safely through per-connection transactional dedupe.
    pub async fn handle(
        &self,
        correlation_id: CorrelationId,
        delivery: &str,
        event: &str,
        signature: &str,
        body: &[u8],
        payload_hash: [u8; 32],
    ) -> Result<(), TenancyFailure> {
        if self.app_id <= 0 {
            return Err(TenancyFailure::Internal);
        }
        let Some(event) = self
            .verifier
            .verify_delivery(delivery, event, signature, body)
            .map_err(|_| TenancyFailure::InvalidInput)?
        else {
            return Ok(());
        };
        if event.app_id.as_str() != self.app_id.to_string() {
            return Err(TenancyFailure::InvalidInput);
        }
        let decision = invalidation(&event.change)?;
        let installation_id = canonical_id(event.installation_id.as_str())?;
        let account_id = canonical_id(event.account_id.as_str())?;
        let observation = Arc::new(VerifiedGitLifecycle {
            app_id: self.app_id,
            installation_id,
            account_id,
            event,
            payload_hash,
            correlation_id,
        });
        let mut after = None;
        loop {
            let page = self.repository.routes(&observation, after).await?;
            if page.items.len() > 100 || (page.has_more && page.items.is_empty()) {
                return Err(TenancyFailure::Internal);
            }
            for route in page.items {
                if after.is_some_and(|previous| route <= previous) {
                    return Err(TenancyFailure::Internal);
                }
                let context = TenantContext::new(
                    route.organization_id,
                    Actor::System(SystemActor::Manager),
                    correlation_id,
                );
                self.repository
                    .apply(
                        GitLifecycleScope {
                            context,
                            route,
                            observation: observation.clone(),
                        },
                        decision.clone(),
                    )
                    .await?;
                after = Some(route);
            }
            if !page.has_more {
                return Ok(());
            }
        }
    }
}

fn canonical_id(value: &str) -> Result<i64, TenancyFailure> {
    value
        .parse::<i64>()
        .ok()
        .filter(|id| *id > 0 && id.to_string() == value)
        .ok_or(TenancyFailure::InvalidInput)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::providers::ExternalId;
    #[test]
    fn verified_routing_identities_are_positive_canonical_and_database_representable() {
        assert_eq!(canonical_id("9007199254740993"), Ok(9_007_199_254_740_993));
        for malformed in ["0", "-1", "01", "+1", "1.0", "9223372036854775808", "../7"] {
            assert_eq!(canonical_id(malformed), Err(TenancyFailure::InvalidInput));
        }
    }
    #[test]
    fn positive_or_reordered_lifecycle_observations_never_restore_authority() {
        assert_eq!(
            invalidation(&InstallationChange::RequiresVerification),
            Ok(GitInvalidation::ObserveOnly)
        );
        for change in [
            InstallationChange::Removed,
            InstallationChange::Suspended,
            InstallationChange::RepositorySelectionInvalid,
        ] {
            assert_eq!(invalidation(&change), Ok(GitInvalidation::Installation));
        }
        assert_eq!(
            invalidation(&InstallationChange::RepositoriesRemoved(vec![
                ExternalId::new("456").unwrap()
            ])),
            Ok(GitInvalidation::Repositories(vec![456]))
        );
        for ids in [vec!["456", "456"], vec!["../456"], vec!["0"], vec!["0456"]] {
            assert_eq!(
                invalidation(&InstallationChange::RepositoriesRemoved(
                    ids.into_iter()
                        .map(|id| ExternalId::new(id).unwrap())
                        .collect()
                )),
                Err(TenancyFailure::InvalidInput)
            );
        }
    }
}
