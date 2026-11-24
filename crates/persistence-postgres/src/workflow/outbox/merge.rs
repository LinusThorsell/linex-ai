//! Scoped Git merge admission and atomic verified completion.

use linex_application::{
    AuthorizationGrant, BoxFuture, RequestMerge,
    ports::providers::ObservedMerge,
    workflow::{
        merge_delivery::MergeDeliveryRepository,
        transitions::{
            MergeJobInput, MergeObservation, ObservationOutcome, TaskObservation,
            VerifiedTaskSignal,
        },
    },
};

use super::{
    AdmissionMode, AttemptFact, DeliveryCode, DeliveryResult, DomainEventId, EFFECT_VERSION,
    EffectKind, EffectLease, EffectRoute, MAX_ATTEMPTS, PostgresPersistence, ProjectId, Revision,
    TaskId, TaskRoute, WorkflowFailure, append_fact, begin_observation, begin_provider_effect,
    claim, context_error, db, due_in_lane, enter_provider_effect_work, finish, internal,
    lock_effect,
};
use crate::workflow::{
    begin,
    transitions::{
        git::{authorize_effect_send, deny_effect_send, invalidate_merge_head, merge_effect_state},
        observations::apply_observation_in_transaction,
    },
};

struct Issuer {
    task: TaskRoute,
    revision: Revision,
    observation_revision: i64,
}

async fn issuer(
    p: &PostgresPersistence,
    lease: EffectLease,
) -> Result<Option<Issuer>, WorkflowFailure> {
    let mut tx = begin_provider_effect(&p.pool, lease.route)
        .await
        .map_err(context_error)?;
    let row = sqlx::query_as::<_, (uuid::Uuid, uuid::Uuid, i64, i64)>(
        "SELECT project_id,task_id,task_revision,git_observation_revision FROM linex.provider_effects
         WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4
           AND kind='merge_pull_request' AND payload_version=$5 AND lease_until>clock_timestamp()",
    ).bind(lease.route.organization.as_uuid()).bind(lease.route.id.as_uuid())
    .bind(lease.owner.as_uuid()).bind(lease.fence).bind(EFFECT_VERSION)
    .fetch_optional(&mut *tx).await.map_err(db)?;
    tx.commit().await.map_err(db)?;
    row.map(|(project, task, revision, observation_revision)| {
        Ok(Issuer {
            task: TaskRoute {
                organization: lease.route.organization,
                project: ProjectId::from_uuid(project).map_err(internal)?,
                task: TaskId::from_uuid(task).map_err(internal)?,
            },
            revision: Revision::new(revision).map_err(internal)?,
            observation_revision,
        })
    })
    .transpose()
}

impl MergeDeliveryRepository for PostgresPersistence {
    fn due_merge_effects(&self) -> BoxFuture<'_, Result<Vec<EffectRoute>, WorkflowFailure>> {
        Box::pin(due_in_lane(self, EffectKind::MergePullRequest))
    }

    fn claim_merge_effect(
        &self,
        route: EffectRoute,
        owner: DomainEventId,
    ) -> BoxFuture<'_, Result<Option<(EffectLease, AdmissionMode)>, WorkflowFailure>> {
        Box::pin(async move {
            let mut tx = begin_provider_effect(&self.pool, route)
                .await
                .map_err(context_error)?;
            let claimed = claim(&mut tx, route, owner, EffectKind::MergePullRequest).await?;
            tx.commit().await.map_err(db)?;
            Ok(claimed)
        })
    }

    fn merge_effect_input(
        &self,
        lease: EffectLease,
    ) -> BoxFuture<'_, Result<Option<MergeJobInput>, WorkflowFailure>> {
        Box::pin(async move {
            let Some(issued) = issuer(self, lease).await? else {
                return Ok(None);
            };
            let (mut tx, scope) =
                begin_observation(self, lease.route.manager_context(), issued.task).await?;
            let input = merge_effect_state(
                &mut tx,
                scope,
                issued.task,
                issued.revision,
                issued.observation_revision,
            )
            .await?;
            tx.commit().await.map_err(db)?;
            Ok(input)
        })
    }

    fn admit_merge_send(
        &self,
        grant: AuthorizationGrant<RequestMerge>,
        lease: EffectLease,
        observation: MergeObservation,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>> {
        Box::pin(async move {
            let Some(issued) = issuer(self, lease).await? else {
                return Ok(false);
            };
            let (mut tx, scope) = begin(self, grant, true).await?;
            crate::context::enter_merge_settings_read(&mut tx, scope.org, scope.correlation)
                .await
                .map_err(context_error)?;
            let Some(input) = merge_effect_state(
                &mut tx,
                scope,
                issued.task,
                issued.revision,
                issued.observation_revision,
            )
            .await?
            else {
                return Ok(false);
            };
            crate::context::restore_project_context(&mut tx, grant)
                .await
                .map_err(context_error)?;
            if !authorize_effect_send(&mut tx, scope, input, &observation).await? {
                return Ok(false);
            }
            enter_provider_effect_work(&mut tx, lease.route)
                .await
                .map_err(context_error)?;
            let marked = sqlx::query_scalar::<_, bool>(
                "UPDATE linex.provider_effects SET send_pending=true,attempts=attempts+1
                 WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4
                   AND kind='merge_pull_request' AND NOT send_pending AND lease_until>clock_timestamp()
                   AND attempts<$5
                 RETURNING true",
            ).bind(lease.route.organization.as_uuid()).bind(lease.route.id.as_uuid())
            .bind(lease.owner.as_uuid()).bind(lease.fence).bind(MAX_ATTEMPTS).fetch_optional(&mut *tx).await.map_err(db)?;
            if marked != Some(true) {
                return Ok(false);
            }
            append_fact(&mut tx, lease, AttemptFact::marker("send")).await?;
            tx.commit().await.map_err(db)?;
            Ok(true)
        })
    }

    fn deny_merge_effect(
        &self,
        lease: EffectLease,
        observation: MergeObservation,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>> {
        Box::pin(async move {
            let Some(issued) = issuer(self, lease).await? else {
                return Ok(false);
            };
            if issued.task != observation.route || issued.revision != observation.revision {
                return Ok(false);
            }
            let (mut tx, scope) =
                begin_observation(self, lease.route.manager_context(), issued.task).await?;
            let outcome = deny_effect_send(&mut tx, scope, observation).await?;
            if !matches!(outcome, ObservationOutcome::Applied(_)) {
                return Ok(false);
            }
            enter_provider_effect_work(&mut tx, lease.route)
                .await
                .map_err(context_error)?;
            let Some(effect) = lock_effect(&mut tx, lease).await? else {
                return Ok(false);
            };
            if sqlx::Row::get::<bool, _>(&effect, "send_pending") {
                return Ok(false);
            }
            if !finish(
                &mut tx,
                lease,
                DeliveryResult::Blocked(DeliveryCode::Forbidden),
            )
            .await?
            {
                return Ok(false);
            }
            tx.commit().await.map_err(db)?;
            Ok(true)
        })
    }

    fn invalidate_merge_effect_head(
        &self,
        lease: EffectLease,
        observation: MergeObservation,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>> {
        Box::pin(async move {
            let Some(issued) = issuer(self, lease).await? else {
                return Ok(false);
            };
            let (mut tx, scope) =
                begin_observation(self, lease.route.manager_context(), issued.task).await?;
            let Some(input) = merge_effect_state(
                &mut tx,
                scope,
                issued.task,
                issued.revision,
                issued.observation_revision,
            )
            .await?
            else {
                return Ok(false);
            };
            let outcome = invalidate_merge_head(&mut tx, scope, input, observation).await?;
            if !matches!(outcome, ObservationOutcome::Applied(_)) {
                return Ok(false);
            }
            enter_provider_effect_work(&mut tx, lease.route)
                .await
                .map_err(context_error)?;
            let Some(effect) = lock_effect(&mut tx, lease).await? else {
                return Ok(false);
            };
            if sqlx::Row::get::<bool, _>(&effect, "send_pending")
                || !finish(
                    &mut tx,
                    lease,
                    DeliveryResult::Blocked(DeliveryCode::Obsolete),
                )
                .await?
            {
                return Ok(false);
            }
            tx.commit().await.map_err(db)?;
            Ok(true)
        })
    }

    fn confirm_merge_effect(
        &self,
        lease: EffectLease,
        result: ObservedMerge,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>> {
        Box::pin(async move {
            let Some(issued) = issuer(self, lease).await? else {
                return Ok(false);
            };
            let (mut tx, scope) =
                begin_observation(self, lease.route.manager_context(), issued.task).await?;
            let Some(input) = merge_effect_state(
                &mut tx,
                scope,
                issued.task,
                issued.revision,
                issued.observation_revision,
            )
            .await?
            else {
                return Ok(false);
            };
            let pr = input.pull_request;
            if result.receipt.effect_id != lease.route.id
                || result.target != input.target
                || result.number != pr.number
                || result.head != pr.head
                || (
                    result.repository.scope.organization_id,
                    result.repository.scope.connection_id,
                    result.repository.id,
                ) != (pr.organization, pr.connection, pr.repository.clone())
            {
                return Err(WorkflowFailure::Conflict);
            }
            let outcome = apply_observation_in_transaction(
                &mut tx,
                scope,
                TaskObservation {
                    route: issued.task,
                    expected_revision: issued.revision,
                    signal: VerifiedTaskSignal::GitHubMerge(pr),
                },
                None,
                None,
            )
            .await?;
            if !matches!(outcome, ObservationOutcome::Applied(status) if status.lifecycle == linex_domain::workflow::TaskLifecycle::Completed)
            {
                return Ok(false);
            }
            enter_provider_effect_work(&mut tx, lease.route)
                .await
                .map_err(context_error)?;
            if !finish(
                &mut tx,
                lease,
                DeliveryResult::MergeConfirmed(result.receipt.provider_id),
            )
            .await?
            {
                return Ok(false);
            }
            tx.commit().await.map_err(db)?;
            Ok(true)
        })
    }
}
