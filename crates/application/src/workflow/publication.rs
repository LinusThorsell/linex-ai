//! Qualify a ready pull request from a checked candidate and independent reads.

use linex_domain::DomainEventId;

use crate::{
    TenantContext,
    ports::providers::{
        EffectCertainty, FailureKind, GitProvider, GitPublicationProvider, ProviderFailure,
        ReadyPublicationRequest,
    },
};

use super::transitions::{PublicationChecks, PullRequestObservation, VerifiedExecutionFact};

#[derive(Debug, thiserror::Error)]
pub enum PublicationError {
    #[error("independent checks did not qualify ready publication")]
    Validation,
    #[error("publication does not match the checked branch and pull request")]
    Mismatch,
    #[error(transparent)]
    Provider(#[from] ProviderFailure),
}

/// Observation, not a mutation acknowledgement, establishes the exact ready
/// PR. A restarted caller uses the original effect and looks it up first.
///
/// # Errors
/// Fails closed on incomplete checks, uncertain absence, mismatched scope or
/// refs, provider failure, and an unconfirmed result.
pub async fn publish_verified(
    provider: &(impl GitProvider + GitPublicationProvider),
    context: TenantContext,
    request: ReadyPublicationRequest,
    lineage: DomainEventId,
    checks: PublicationChecks,
) -> Result<VerifiedExecutionFact, PublicationError> {
    if checks != PublicationChecks::Passed {
        return Err(PublicationError::Validation);
    }
    let lookup = || provider.observe_publication(context, &request.repository, request.effect_id);
    let observed = match lookup().await {
        Ok(pr) => pr,
        Err(error)
            if error.kind == FailureKind::Missing
                && error.certainty == EffectCertainty::Rejected =>
        {
            match provider.publish_ready(context, request.clone()).await {
                Ok(receipt) if receipt.value.effect_id != request.effect_id => {
                    return Err(PublicationError::Mismatch);
                }
                Ok(_) => {}
                Err(error) if error.certainty == EffectCertainty::Unknown => {}
                Err(error) => return Err(error.into()),
            }
            lookup().await?
        }
        Err(error) => return Err(error.into()),
    }
    .value;
    let remote = provider
        .observe_head(context, &request.repository, &request.branch)
        .await?
        .value;
    if !observed.ready
        || observed.repository != request.repository
        || observed.branch != request.branch
        || observed.target != request.target
        || observed.head != request.head
        || remote.repository != request.repository
        || remote.reference != request.branch
        || remote.commit != request.head
    {
        return Err(PublicationError::Mismatch);
    }
    Ok(VerifiedExecutionFact::ReadyPublication {
        expected_push: request.head,
        checks,
        verified: PullRequestObservation {
            organization: observed.repository.scope.organization_id,
            connection: observed.repository.scope.connection_id,
            repository: observed.repository.id,
            lineage,
            number: observed.number,
            head: remote.commit,
        },
    })
}
