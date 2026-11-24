//! Authorization, mutation and independent confirmation of one merge effect.

use linex_domain::DomainEventId;

use crate::{
    AuthenticatedUserContext, AuthorizationGrant, BoxFuture, RequestMerge, TenancyFailure,
    authorize_project,
    ports::providers::{
        EffectCertainty, FailureKind, GitMergeProvider, MergeEffectObservation,
        MergePullRequestRequest, ObservedMerge, Operation, ProviderKind, RateObservation, Resource,
    },
};

use super::{
    WorkflowFailure,
    outbox::{
        AdmissionMode, DeliveryCode, DeliveryResult, EffectLease, EffectRoute, OutboxRepository,
        classify_failure, retryable,
    },
    transitions::{
        MergeJobInput, MergeObservation, MergeRequirements, TaskMergeRepository,
        qualify_merge_check,
    },
};

pub trait MergeDeliveryRepository: TaskMergeRepository + OutboxRepository {
    fn due_merge_effects(&self) -> BoxFuture<'_, Result<Vec<EffectRoute>, WorkflowFailure>>;
    fn claim_merge_effect(
        &self,
        route: EffectRoute,
        owner: DomainEventId,
    ) -> BoxFuture<'_, Result<Option<(EffectLease, AdmissionMode)>, WorkflowFailure>>;
    fn merge_effect_input(
        &self,
        lease: EffectLease,
    ) -> BoxFuture<'_, Result<Option<MergeJobInput>, WorkflowFailure>>;
    fn admit_merge_send(
        &self,
        grant: AuthorizationGrant<RequestMerge>,
        lease: EffectLease,
        observation: MergeObservation,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>>;
    fn deny_merge_effect(
        &self,
        lease: EffectLease,
        observation: MergeObservation,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>>;
    fn invalidate_merge_effect_head(
        &self,
        lease: EffectLease,
        observation: MergeObservation,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>>;
    fn confirm_merge_effect(
        &self,
        lease: EffectLease,
        result: ObservedMerge,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>>;
}

/// Observes a previously marked send and reopens sending only on definitive
/// non-application. Fresh sends recheck requirements and actor authority.
///
/// # Errors
/// Returns a safe workflow error for substituted inputs or storage failures.
pub async fn deliver_merge(
    repository: &impl MergeDeliveryRepository,
    provider: &impl GitMergeProvider,
    lease: EffectLease,
    mode: AdmissionMode,
    resource: &Resource,
) -> Result<bool, WorkflowFailure> {
    let Some(input) = repository.merge_effect_input(lease).await? else {
        return Ok(false);
    };
    let context = lease.route.manager_context();
    let pr = &input.pull_request;
    if (pr.organization, pr.connection, &pr.repository)
        != (
            resource.scope.organization_id,
            resource.scope.connection_id,
            &resource.id,
        )
    {
        return Err(WorkflowFailure::Conflict);
    }
    let request = MergePullRequestRequest {
        repository: resource.clone(),
        number: pr.number,
        expected_head: pr.head.clone(),
        expected_target: input.target.clone(),
        method: input.method,
        effect_id: lease.route.id,
        fence: lease.fence,
    };
    if mode == AdmissionMode::Send {
        let (requirements, rate) = match provider
            .observe_merge_requirements(context, resource, pr.number)
            .await
        {
            Ok(read)
                if read.metadata.provider == ProviderKind::Git
                    && read.metadata.operation == Operation::GitMergeRequirements =>
            {
                (read.value, read.metadata.rate)
            }
            Err(failure)
                if failure.metadata.provider == ProviderKind::Git
                    && failure.metadata.operation == Operation::GitMergeRequirements =>
            {
                let code = classify_failure(failure.kind);
                let result = if retryable(code) {
                    DeliveryResult::MergeWait {
                        code,
                        rate: failure.metadata.rate,
                    }
                } else {
                    DeliveryResult::Blocked(code)
                };
                return repository.finish_effect(lease, result).await;
            }
            _ => return Err(WorkflowFailure::Conflict),
        };
        let observation = qualify_merge_check(input, resource, requirements)?;
        if observation.pull_request.head != request.expected_head {
            return repository
                .invalidate_merge_effect_head(lease, observation)
                .await;
        }
        if observation.requirements != MergeRequirements::Satisfied {
            return repository
                .finish_effect(
                    lease,
                    DeliveryResult::MergeWait {
                        code: DeliveryCode::Released,
                        rate,
                    },
                )
                .await;
        }
        if !authorize_send(repository, lease, observation).await? {
            return Ok(false);
        }
        if let Err(failure) = provider.merge_pull_request(context, request.clone()).await
            && failure.certainty == EffectCertainty::Rejected
            && failure.metadata.provider == ProviderKind::Git
            && failure.metadata.operation == Operation::GitMerge
        {
            let code = if failure.kind == FailureKind::Conflict {
                // Recheck the provider's head, target and requirements on retry.
                DeliveryCode::Released
            } else {
                classify_failure(failure.kind)
            };
            return repository
                .finish_effect(
                    lease,
                    DeliveryResult::Rejected {
                        code,
                        rate: failure.metadata.rate,
                    },
                )
                .await;
        }
    }
    reconcile_merge(repository, provider, lease, mode, request).await
}

async fn reconcile_merge(
    repository: &impl MergeDeliveryRepository,
    provider: &impl GitMergeProvider,
    lease: EffectLease,
    mode: AdmissionMode,
    request: MergePullRequestRequest,
) -> Result<bool, WorkflowFailure> {
    let (code, rate) = match provider
        .observe_merge(lease.route.manager_context(), &request)
        .await
    {
        Ok(read)
            if read.metadata.provider == ProviderKind::Git
                && read.metadata.operation == Operation::GitMergeRead =>
        {
            match read.value {
                MergeEffectObservation::Applied(observation)
                    if observation.repository == request.repository
                        && observation.number == request.number
                        && observation.head == request.expected_head
                        && observation.target == request.expected_target
                        && observation.receipt.effect_id == request.effect_id =>
                {
                    return repository.confirm_merge_effect(lease, observation).await;
                }
                MergeEffectObservation::Unapplied(verified)
                    if mode == AdmissionMode::Observe && verified == request =>
                {
                    return repository
                        .finish_effect(
                            lease,
                            DeliveryResult::Rejected {
                                code: DeliveryCode::Released,
                                rate: read.metadata.rate,
                            },
                        )
                        .await;
                }
                _ => (DeliveryCode::Uncertain, read.metadata.rate),
            }
        }
        Err(failure)
            if failure.metadata.provider == ProviderKind::Git
                && failure.metadata.operation == Operation::GitMergeRead =>
        {
            let code = if failure.kind == FailureKind::Throttled {
                DeliveryCode::RateLimited
            } else {
                DeliveryCode::Uncertain
            };
            (code, failure.metadata.rate)
        }
        _ => (DeliveryCode::Uncertain, RateObservation::default()),
    };
    repository
        .finish_effect(lease, DeliveryResult::MergeWait { code, rate })
        .await
}

async fn authorize_send(
    repository: &impl MergeDeliveryRepository,
    lease: EffectLease,
    observation: MergeObservation,
) -> Result<bool, WorkflowFailure> {
    let context = lease.route.manager_context();
    let actor = repository
        .merge_command_actor(context, observation.route, observation.command_id)
        .await?;
    let auth =
        AuthenticatedUserContext::from_authenticated_session(actor, context.correlation_id());
    let grant =
        authorize_project::<RequestMerge>(repository, auth, observation.route.project).await;
    let admitted = match grant {
        Ok(grant) => {
            repository
                .admit_merge_send(grant, lease, observation.clone())
                .await
        }
        Err(error) => Err(error.into()),
    };
    if matches!(
        admitted,
        Err(WorkflowFailure::Access(
            TenancyFailure::Forbidden
                | TenancyFailure::NotFound
                | TenancyFailure::OrganizationSuspended
        ))
    ) {
        repository.deny_merge_effect(lease, observation).await?;
        return Ok(false);
    }
    admitted
}
