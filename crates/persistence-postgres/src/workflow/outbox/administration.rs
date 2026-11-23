use linex_application::{
    BoxFuture, PlatformAdminContext, PlatformScope, TenancyFailure,
    workflow::{
        WorkflowFailure,
        outbox::{
            DeliveryDisposition, EFFECT_VERSION, EffectKind, EffectRecovery,
            PlatformOutboxRepository, RecoveryAction, recover_disposition,
        },
    },
};
use linex_domain::AuditEventId;
use sqlx::{Row, postgres::PgRow};

use super::{
    PostgresPersistence, Tx, context_error, db, internal, lock_dispatch, now, publish_due,
    scope_provider_effect,
};
use crate::context::begin_platform;

impl PlatformOutboxRepository for PostgresPersistence {
    fn recover_effect(
        &self,
        administrator: PlatformAdminContext,
        decision: EffectRecovery,
    ) -> BoxFuture<'_, Result<DeliveryDisposition, WorkflowFailure>> {
        Box::pin(async move {
            if administrator.scope() != PlatformScope::Organization(decision.route.organization) {
                return Err(TenancyFailure::Forbidden.into());
            }
            let mut tx = begin_platform(&self.pool, administrator)
                .await
                .map_err(context_error)?;
            sqlx::query("SELECT pg_catalog.set_config('linex.workflow_project',$1,true)")
                .bind(decision.project.to_string())
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            scope_provider_effect(&mut tx, decision.route)
                .await
                .map_err(context_error)?;
            let row = sqlx::query(
                "SELECT disposition,send_pending,kind,payload_version,fence
                 FROM linex.provider_effects WHERE organization_id=$1 AND id=$2 AND project_id=$3 FOR UPDATE",
            )
            .bind(decision.route.organization.as_uuid()).bind(decision.route.id.as_uuid())
            .bind(decision.project.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?
            .ok_or(TenancyFailure::NotFound)?;
            lock_dispatch(&mut tx, decision.route).await?;
            let state = apply_recovery(&mut tx, administrator, &decision, &row).await?;
            tx.commit().await.map_err(db)?;
            Ok(state)
        })
    }
}

async fn apply_recovery(
    tx: &mut Tx<'_>,
    admin: PlatformAdminContext,
    decision: &EffectRecovery,
    row: &PgRow,
) -> Result<DeliveryDisposition, WorkflowFailure> {
    let prior = row.try_get::<&str, _>("disposition").map_err(internal)?;
    let unresolved: bool = row.try_get("send_pending").map_err(internal)?;
    let supported = row.try_get::<i32, _>("payload_version").map_err(internal)? == EFFECT_VERSION
        && row.try_get::<&str, _>("kind").map_err(internal)? == EffectKind::PlaneCompleted.as_str();
    let next = recover_disposition(decision.action, prior, unresolved, supported)
        .ok_or(WorkflowFailure::Conflict)?;
    let action = match decision.action {
        RecoveryAction::Retry => "outbox.retry",
        RecoveryAction::Discard => "outbox.discard",
    };
    let at = now(tx).await?.as_offset_datetime();
    let (changed, available): (i64, time::OffsetDateTime) = sqlx::query_as(
        "UPDATE linex.provider_effects SET disposition=$4,fence=fence+1,available_at=GREATEST(available_at,$5),
          attempts=CASE WHEN $6 THEN 0 ELSE attempts END,lease_owner=NULL,lease_until=NULL
         WHERE organization_id=$1 AND id=$2 AND fence=$3
           AND (lease_until IS NULL OR lease_until<=clock_timestamp()) RETURNING fence,available_at",
    )
    .bind(decision.route.organization.as_uuid())
    .bind(decision.route.id.as_uuid())
    .bind(decision.expected_fence)
    .bind(next.as_str())
    .bind(at)
    .bind(next.is_due())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(WorkflowFailure::Conflict)?;
    publish_due(tx, decision.route, next.is_due().then_some(available)).await?;
    let before = serde_json::json!({"disposition": prior, "send_pending": unresolved, "fence": decision.expected_fence});
    let after = serde_json::json!({"disposition": next.as_str(), "send_pending": unresolved, "fence": changed});
    sqlx::query(
        "INSERT INTO linex.audit_events
         (id,actor_type,actor_user_id,effective_scope,organization_id,project_id,action,target_type,target_id,
          before_state,after_state,reason,correlation_id,occurred_at)
         VALUES($1,'authenticated_user',$2,'platform_organization',$3,$4,$5,'provider_effect',$6,$7::jsonb,$8::jsonb,$9,$10,clock_timestamp())",
    )
    .bind(AuditEventId::generate().as_uuid()).bind(admin.administrator_id().as_uuid())
    .bind(decision.route.organization.as_uuid()).bind(decision.project.as_uuid()).bind(action)
    .bind(decision.route.id.as_uuid()).bind(before.to_string()).bind(after.to_string())
    .bind(decision.reason.as_str()).bind(admin.correlation_id().as_uuid()).execute(&mut **tx).await.map_err(db)?;
    Ok(next)
}
