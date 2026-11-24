//! Authorization, mutation and independent confirmation of one merge effect.

use linex_domain::{DomainEventId, MergeMethod};

use crate::{
    AuthenticatedUserContext, AuthorizationGrant, BoxFuture, RequestMerge, TenancyFailure,
    authorize_project,
    ports::providers::{
        EffectCertainty, GitMergeProvider, MergePullRequestRequest, ObservedMerge, RateObservation,
        Resource,
    },
};

use super::{
    WorkflowFailure,
    outbox::{
        AdmissionMode, DeliveryCode, DeliveryResult, EffectLease, EffectRoute, OutboxRepository,
        classify_failure,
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
    fn confirm_merge_effect(
        &self,
        lease: EffectLease,
        result: ObservedMerge,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>>;
}

/// Observes a previously marked send without issuing another merge. A fresh
/// send checks current requirements and actor authority before admission.
///
/// # Errors
/// Returns a safe workflow error for substituted inputs or storage failures.
pub async fn deliver_merge(
    repository: &impl MergeDeliveryRepository,
    provider: &impl GitMergeProvider,
    lease: EffectLease,
    mode: AdmissionMode,
    resource: &Resource,
    method: MergeMethod,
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
        method,
        effect_id: lease.route.id,
    };
    if mode == AdmissionMode::Send {
        let requirements = match provider
            .observe_merge_requirements(context, resource, pr.number)
            .await
        {
            Ok(read) => read.value,
            Err(failure) => {
                return repository
                    .finish_effect(
                        lease,
                        DeliveryResult::Blocked(classify_failure(failure.kind)),
                    )
                    .await;
            }
        };
        let observation = qualify_merge_check(input, resource, requirements)?;
        if observation.pull_request.head != request.expected_head
            || observation.requirements != MergeRequirements::Satisfied
        {
            return repository
                .finish_effect(lease, DeliveryResult::Blocked(DeliveryCode::Released))
                .await;
        }
        if !authorize_send(repository, lease, observation).await? {
            return Ok(false);
        }
        let result = provider.merge_pull_request(context, request.clone()).await;
        if let Err(failure) = result
            && failure.certainty == EffectCertainty::Rejected
        {
            return repository
                .finish_effect(
                    lease,
                    DeliveryResult::Rejected {
                        code: classify_failure(failure.kind),
                        rate: failure.metadata.rate,
                    },
                )
                .await;
        }
    }
    let result = provider
        .observe_merge(context, resource, request.number, request.effect_id)
        .await;
    if let Ok(observation) = result
        && observation.value.repository == request.repository
        && observation.value.number == request.number
        && observation.value.head == request.expected_head
        && observation.value.receipt.effect_id == request.effect_id
    {
        return repository
            .confirm_merge_effect(lease, observation.value)
            .await;
    }
    repository
        .finish_effect(
            lease,
            DeliveryResult::Uncertain {
                code: DeliveryCode::Uncertain,
                rate: RateObservation::default(),
                action: None,
            },
        )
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
