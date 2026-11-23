//! Scope-bound local keyset and atomic requeue of observation-only work.

use linex_application::{
    BoxFuture,
    workflow::{
        WorkflowFailure,
        jobs::{DISPATCH_LIMIT, LEASE_SECONDS},
        outbox::{EffectLease, EffectRoute},
        reconciliation::{
            CURSOR_LIFETIME_SECONDS, CheckpointLease, CheckpointRoute, PAGE_SIZE,
            RECONCILIATION_INTERVAL_SECONDS, ReconciliationCursor, ReconciliationRepository,
        },
    },
};
use linex_domain::{DomainEventId, OrganizationId, ProviderEffectId, UtcTimestamp};
use sqlx::{Row, postgres::PgRow};
use time::OffsetDateTime;

use super::{
    AttemptFact, PostgresPersistence, Tx, append_fact, context_error, db, internal, lock_dispatch,
    now, publish_due,
};
use crate::context::{
    begin_reconciliation, begin_reconciliation_dispatch, enter_provider_effect_work,
    enter_reconciliation,
};

pub(super) async fn issue(
    tx: &mut Tx<'_>,
    organization: OrganizationId,
    id: DomainEventId,
) -> Result<(), WorkflowFailure> {
    let available_at = sqlx::query_scalar::<_, OffsetDateTime>(
        "INSERT INTO linex.provider_reconciliation
         (organization_id,id,project_id,anchor_task_id,plane_connection_id,plane_workspace,plane_project_id,feed,available_at)
         SELECT i.organization_id,i.id,i.project_id,i.task_id,t.plane_connection_id,t.plane_workspace,t.plane_project_id,
             'plane_completion_comments',clock_timestamp()+make_interval(secs=>$3)
         FROM linex.task_transition_intents i
         JOIN linex.tasks t ON (t.organization_id,t.project_id,t.id)=(i.organization_id,i.project_id,i.task_id)
         WHERE i.organization_id=$1 AND i.id=$2 AND i.kind='plane_completed'
         ON CONFLICT (organization_id,project_id,plane_connection_id,plane_workspace,plane_project_id,feed)
         DO NOTHING RETURNING available_at",
    )
    .bind(organization.as_uuid()).bind(id.as_uuid()).bind(RECONCILIATION_INTERVAL_SECONDS)
    .fetch_optional(&mut **tx).await.map_err(db)?;
    if let Some(at) = available_at {
        sqlx::query(
            "INSERT INTO linex.provider_reconciliation_dispatch (organization_id,checkpoint_id,due_at)
             VALUES ($1,$2,$3)",
        )
        .bind(organization.as_uuid()).bind(id.as_uuid()).bind(at)
        .execute(&mut **tx).await.map_err(db)?;
    }
    Ok(())
}

async fn publish(
    tx: &mut Tx<'_>,
    route: CheckpointRoute,
    due: OffsetDateTime,
) -> Result<(), WorkflowFailure> {
    let changed = sqlx::query(
        "UPDATE linex.provider_reconciliation_dispatch SET due_at=$3
         WHERE organization_id=$1 AND checkpoint_id=$2",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .bind(due)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    if changed.rows_affected() != 1 {
        return Err(WorkflowFailure::Conflict);
    }
    Ok(())
}

async fn lock_routing(tx: &mut Tx<'_>, route: CheckpointRoute) -> Result<(), WorkflowFailure> {
    sqlx::query_scalar::<_, uuid::Uuid>(
        "SELECT checkpoint_id FROM linex.provider_reconciliation_dispatch
         WHERE organization_id=$1 AND checkpoint_id=$2 FOR UPDATE",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

async fn claim(
    tx: &mut Tx<'_>,
    route: CheckpointRoute,
    owner: DomainEventId,
) -> Result<Option<CheckpointLease>, WorkflowFailure> {
    let found = sqlx::query_scalar::<_, bool>(
        "SELECT true FROM linex.provider_reconciliation
         WHERE organization_id=$1 AND id=$2 AND COALESCE(lease_until,available_at)<=clock_timestamp()
         FOR UPDATE SKIP LOCKED",
    )
    .bind(route.organization.as_uuid()).bind(route.id.as_uuid())
    .fetch_optional(&mut **tx).await.map_err(db)?;
    if found.is_none() {
        return Ok(None);
    }
    lock_routing(tx, route).await?;
    let (fence, until): (i64, OffsetDateTime) = sqlx::query_as(
        "UPDATE linex.provider_reconciliation SET fence=fence+1,lease_owner=$3,
           lease_until=clock_timestamp()+make_interval(secs=>$4)
         WHERE organization_id=$1 AND id=$2 RETURNING fence,lease_until",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .bind(owner.as_uuid())
    .bind(LEASE_SECONDS)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    publish(tx, route, until).await?;
    Ok(Some(CheckpointLease {
        route,
        owner,
        fence,
    }))
}

fn cursor(
    row: &PgRow,
    observed: UtcTimestamp,
) -> Result<Option<ReconciliationCursor>, WorkflowFailure> {
    let id: Option<uuid::Uuid> = row.try_get("cursor_id").map_err(internal)?;
    let Some(id) = id else {
        return Ok(None);
    };
    let until: OffsetDateTime = row.try_get("cursor_until").map_err(internal)?;
    Ok(ReconciliationCursor {
        after: DomainEventId::from_uuid(id).map_err(internal)?,
        expires_at: UtcTimestamp::from_offset_datetime(until).map_err(internal)?,
    }
    .current(observed))
}

async fn candidates(
    tx: &mut Tx<'_>,
    route: CheckpointRoute,
    cursor: Option<ReconciliationCursor>,
) -> Result<Vec<uuid::Uuid>, WorkflowFailure> {
    // The NIL UUID is a SQL-only initial lower bound. Real identities are UUIDv7.
    sqlx::query_scalar(
        "SELECT e.id FROM linex.provider_effects e
         JOIN linex.provider_reconciliation c
           ON (c.organization_id,c.project_id,c.plane_connection_id,c.plane_workspace,c.plane_project_id)=
              (e.organization_id,e.project_id,e.plane_connection_id,e.plane_workspace,e.plane_project_id)
         WHERE c.organization_id=$1 AND c.id=$2 AND e.id>$3 AND e.kind='plane_completed'
           AND e.disposition='dead_letter' AND e.send_pending AND e.last_code='exhausted' AND NOT e.reconciled
         ORDER BY e.id LIMIT $4",
    )
    .bind(route.organization.as_uuid()).bind(route.id.as_uuid())
    .bind(cursor.map_or(uuid::Uuid::nil(), |cursor| cursor.after.as_uuid()))
    .bind(PAGE_SIZE+1).fetch_all(&mut **tx).await.map_err(db)
}

async fn schedule_observation(
    tx: &mut Tx<'_>,
    checkpoint: CheckpointLease,
    id: uuid::Uuid,
) -> Result<(), WorkflowFailure> {
    let route = EffectRoute {
        organization: checkpoint.route.organization,
        id: ProviderEffectId::from_uuid(id).map_err(internal)?,
    };
    enter_provider_effect_work(tx, route)
        .await
        .map_err(context_error)?;
    let locked = sqlx::query_scalar::<_, bool>(
        "SELECT true FROM linex.provider_effects
         WHERE organization_id=$1 AND id=$2 AND disposition='dead_letter'
           AND send_pending AND last_code='exhausted' AND NOT reconciled AND lease_owner IS NULL
         FOR UPDATE SKIP LOCKED",
    )
    .bind(route.organization.as_uuid())
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    if locked.is_none() {
        return Ok(());
    }
    lock_dispatch(tx, route).await?;
    let (fence, due): (i64, OffsetDateTime) = sqlx::query_as(
        "UPDATE linex.provider_effects SET disposition='uncertain',available_at=GREATEST(available_at,clock_timestamp()),
           fence=fence+1,attempts=0,reconciled=true WHERE organization_id=$1 AND id=$2
         RETURNING fence,available_at",
    )
    .bind(route.organization.as_uuid())
    .bind(id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let fact = EffectLease {
        route,
        owner: checkpoint.owner,
        fence,
    };
    append_fact(tx, fact, AttemptFact::marker("reconcile")).await?;
    publish_due(tx, route, Some(due)).await
}

async fn page(tx: &mut Tx<'_>, lease: CheckpointLease) -> Result<bool, WorkflowFailure> {
    let route = lease.route;
    let row = sqlx::query(
        "SELECT cursor_id,cursor_until FROM linex.provider_reconciliation
         WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4 FOR UPDATE",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .bind(lease.owner.as_uuid())
    .bind(lease.fence)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Ok(false);
    };
    lock_routing(tx, route).await?;
    let after = cursor(&row, now(tx).await?)?;
    let mut ids = candidates(tx, route, after).await?;
    let more = i64::try_from(ids.len()).map_err(internal)? > PAGE_SIZE;
    if more {
        ids.pop();
    }
    for &id in &ids {
        schedule_observation(tx, lease, id).await?;
    }
    enter_reconciliation(tx, route)
        .await
        .map_err(context_error)?;
    let next = if more { ids.last().copied() } else { None };
    let delay = if more {
        0
    } else {
        RECONCILIATION_INTERVAL_SECONDS
    };
    let due = sqlx::query_scalar::<_, OffsetDateTime>(
        "UPDATE linex.provider_reconciliation SET lease_owner=NULL,lease_until=NULL,
           cursor_id=$5,cursor_until=CASE WHEN $5 IS NULL THEN NULL
             ELSE COALESCE($6,clock_timestamp()+make_interval(secs=>$7)) END,
           available_at=clock_timestamp()+make_interval(secs=>$8)
         WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4
           AND lease_until>clock_timestamp() RETURNING available_at",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .bind(lease.owner.as_uuid())
    .bind(lease.fence)
    .bind(next)
    .bind(after.map(|cursor| cursor.expires_at.as_offset_datetime()))
    .bind(CURSOR_LIFETIME_SECONDS)
    .bind(delay)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    if let Some(due) = due {
        publish(tx, route, due).await?;
        Ok(true)
    } else {
        Ok(false)
    }
}

impl ReconciliationRepository for PostgresPersistence {
    fn due_checkpoints(&self) -> BoxFuture<'_, Result<Vec<CheckpointRoute>, WorkflowFailure>> {
        Box::pin(async move {
            let mut tx = begin_reconciliation_dispatch(&self.pool)
                .await
                .map_err(context_error)?;
            let due = sqlx::query_as::<_, (uuid::Uuid, uuid::Uuid)>(
                "SELECT organization_id,checkpoint_id FROM linex.provider_reconciliation_dispatch
                 WHERE due_at<=clock_timestamp() ORDER BY due_at,checkpoint_id LIMIT $1",
            )
            .bind(DISPATCH_LIMIT)
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?;
            tx.commit().await.map_err(db)?;
            due.into_iter()
                .map(|(organization, id)| {
                    Ok(CheckpointRoute {
                        organization: OrganizationId::from_uuid(organization).map_err(internal)?,
                        id: DomainEventId::from_uuid(id).map_err(internal)?,
                    })
                })
                .collect()
        })
    }

    fn claim_checkpoint(
        &self,
        route: CheckpointRoute,
        owner: DomainEventId,
    ) -> BoxFuture<'_, Result<Option<CheckpointLease>, WorkflowFailure>> {
        Box::pin(async move {
            let mut tx = begin_reconciliation(&self.pool, route)
                .await
                .map_err(context_error)?;
            let result = claim(&mut tx, route, owner).await?;
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }

    fn reconcile_page(
        &self,
        lease: CheckpointLease,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>> {
        Box::pin(async move {
            let mut tx = begin_reconciliation(&self.pool, lease.route)
                .await
                .map_err(context_error)?;
            let result = page(&mut tx, lease).await?;
            if result {
                tx.commit().await.map_err(db)?;
            } else {
                tx.rollback().await.map_err(db)?;
            }
            Ok(result)
        })
    }
}
