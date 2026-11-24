//! Qualify a ready pull request from a checked candidate and independent reads.

use linex_domain::DomainEventId;

use crate::{
    BoxFuture,
    ports::providers::{
        EffectCertainty, FailureKind, GitProvider, GitPublicationProvider, Operation,
        ProviderFailure, ProviderKind, ReadyPublicationRequest,
    },
};

use super::{
    WorkflowFailure,
    jobs::JobLease,
    outbox::AdmissionMode,
    transitions::{PublicationChecks, PullRequestObservation, VerifiedExecutionFact},
};

pub trait PublicationRepository: Send + Sync {
    fn admit_publication(
        &self,
        lease: JobLease,
        lineage: DomainEventId,
    ) -> BoxFuture<'_, Result<Option<AdmissionMode>, WorkflowFailure>>;
    fn reject_publication(&self, lease: JobLease) -> BoxFuture<'_, Result<(), WorkflowFailure>>;
}

#[derive(Debug, thiserror::Error)]
pub enum PublicationError {
    #[error("independent checks did not qualify ready publication")]
    Validation,
    #[error("publication does not match the checked branch and pull request")]
    Mismatch,
    #[error("publication lease was lost")]
    LeaseLost,
    #[error("an earlier publication has no confirmed outcome")]
    Unconfirmed,
    #[error(transparent)]
    Workflow(#[from] WorkflowFailure),
    #[error(transparent)]
    Provider(#[from] ProviderFailure),
}

/// Independent reads establish the exact ready PR and branch. A restarted
/// caller uses the original effect and looks it up first.
///
/// # Errors
/// Fails closed on incomplete checks, uncertain absence, mismatched scope or
/// refs, provider failure, and an unconfirmed result.
pub async fn publish_verified(
    repository: &impl PublicationRepository,
    provider: &(impl GitProvider + GitPublicationProvider),
    lease: JobLease,
    request: ReadyPublicationRequest,
    lineage: DomainEventId,
    checks: PublicationChecks,
) -> Result<VerifiedExecutionFact, PublicationError> {
    if checks != PublicationChecks::Passed {
        return Err(PublicationError::Validation);
    }
    if request.effect_id.as_uuid() != lease.route.id.as_uuid() {
        return Err(PublicationError::Mismatch);
    }
    let context = lease.route.manager_context();
    let lookup = || provider.observe_publication(context, &request.repository, request.effect_id);
    let observed = match lookup().await {
        Ok(pr) => pr,
        Err(error)
            if error.kind == FailureKind::Missing
                && error.certainty == EffectCertainty::Rejected =>
        {
            match repository.admit_publication(lease, lineage).await? {
                Some(AdmissionMode::Send) => {}
                Some(AdmissionMode::Observe) => return Err(PublicationError::Unconfirmed),
                None => return Err(PublicationError::LeaseLost),
            }
            match provider.publish_ready(context, request.clone()).await {
                Ok(receipt) if receipt.value.effect_id != request.effect_id => {
                    return Err(PublicationError::Mismatch);
                }
                Ok(_) => {}
                Err(error) if error.certainty == EffectCertainty::Unknown => {}
                Err(error) => {
                    if error.metadata.provider == ProviderKind::Git
                        && error.metadata.operation == Operation::GitPublish
                    {
                        repository.reject_publication(lease).await?;
                    }
                    return Err(error.into());
                }
            }
            match lookup().await {
                Err(error) if error.kind == FailureKind::Missing => {
                    return Err(PublicationError::Unconfirmed);
                }
                result => result?,
            }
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
