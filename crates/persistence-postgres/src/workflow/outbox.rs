//! Scoped outbox transactions. No provider call runs inside a transaction.

mod administration;
mod merge;
pub(super) mod reconciliation;
use linex_application::{
    BoxFuture, TenancyFailure,
    ports::providers::{ExternalId, RateObservation, Resource, ResourceScope},
    workflow::{
        WorkflowFailure,
        jobs::{DISPATCH_LIMIT, LEASE_SECONDS},
        outbox::{
            Admission, AdmissionMode, CompletionComment, DeliveryCode, DeliveryDisposition,
            DeliveryResult, EFFECT_VERSION, EffectKind, EffectLease, EffectRoute, MAX_ATTEMPTS,
            OutboxRepository, decide_delivery, retry_at,
        },
        transitions::TaskRoute,
    },
};
use linex_domain::{
    DomainEventId, OrganizationId, ProjectId, ProviderConnectionId, ProviderEffectId, Revision,
    TaskId,
};
use sqlx::{Row, postgres::PgRow};
use time::OffsetDateTime;

use crate::context::{
    begin_provider_effect, begin_provider_effect_dispatch, enter_provider_effect_work,
    scope_provider_effect,
};

use super::{
    PostgresPersistence, Tx, context_error, db, internal, now, status, task,
    transitions::observations::begin_observation,
};

async fn issuer_scope(tx: &mut Tx<'_>, id: uuid::Uuid) -> Result<(), WorkflowFailure> {
    sqlx::query("SELECT pg_catalog.set_config('linex.provider_effect_enqueue',$1,true)")
        .bind(id.to_string())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(())
}

pub(super) async fn issue(
    tx: &mut Tx<'_>,
    organization: OrganizationId,
    id: DomainEventId,
    kind: EffectKind,
) -> Result<(), WorkflowFailure> {
    issuer_scope(tx, id.as_uuid()).await?;
    let state = if kind == EffectKind::PlaneCompleted {
        DeliveryDisposition::Pending
    } else {
        DeliveryDisposition::Deferred
    };
    let merge_revision = if kind == EffectKind::MergePullRequest {
        Some(merge_observation_revision(tx, organization, id).await?)
    } else {
        None
    };
    let effects = sqlx::query(
        "INSERT INTO linex.provider_effects
         (organization_id,id,project_id,task_id,task_revision,kind,payload_version,git_observation_revision,
          plane_connection_id,plane_workspace,plane_project_id,available_at,disposition)
         SELECT i.organization_id,i.id,i.project_id,i.task_id,i.task_revision,i.kind,$4,$6,
           CASE WHEN i.kind<>'merge_pull_request' THEN t.plane_connection_id END,
           CASE WHEN i.kind<>'merge_pull_request' THEN t.plane_workspace END,
           CASE WHEN i.kind<>'merge_pull_request' THEN t.plane_project_id END,i.available_at,$5
         FROM linex.task_transition_intents i
         JOIN linex.tasks t ON (t.organization_id,t.project_id,t.id)=(i.organization_id,i.project_id,i.task_id)
         WHERE i.organization_id=$1 AND i.id=$2 AND i.kind=$3",
    )
    .bind(organization.as_uuid()).bind(id.as_uuid()).bind(kind.as_str())
    .bind(EFFECT_VERSION).bind(state.as_str()).bind(merge_revision)
    .execute(&mut **tx).await.map_err(db)?;
    let routes = sqlx::query(
        "INSERT INTO linex.provider_effect_dispatch (organization_id,effect_id,kind,due_at)
         SELECT organization_id,id,kind,CASE WHEN kind='plane_completed' THEN available_at END
         FROM linex.task_transition_intents WHERE organization_id=$1 AND id=$2",
    )
    .bind(organization.as_uuid())
    .bind(id.as_uuid())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    if effects.rows_affected() != 1 || routes.rows_affected() != 1 {
        return Err(WorkflowFailure::Conflict);
    }
    if kind == EffectKind::PlaneCompleted {
        let health = sqlx::query(
            "INSERT INTO linex.task_sync_health
             (organization_id,project_id,task_id,task_revision,effect_id,kind,disposition)
             SELECT organization_id,project_id,task_id,task_revision,id,kind,'pending'
             FROM linex.task_transition_intents WHERE organization_id=$1 AND id=$2",
        )
        .bind(organization.as_uuid())
        .bind(id.as_uuid())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        if health.rows_affected() != 1 {
            return Err(WorkflowFailure::Conflict);
        }
        reconciliation::issue(tx, organization, id).await?;
    }
    Ok(())
}

/// Called only after a leased merge verification has applied its transition.
/// Activation and the verification-job disposition share the issuing transaction.
pub(super) async fn activate_verified_merge(
    tx: &mut Tx<'_>,
    task: TaskRoute,
    revision: Revision,
) -> Result<(), WorkflowFailure> {
    let id = sqlx::query_scalar::<_, uuid::Uuid>(
        "SELECT id FROM linex.task_transition_intents WHERE organization_id=$1 AND project_id=$2
         AND task_id=$3 AND task_revision=$4 AND kind='merge_pull_request'",
    )
    .bind(task.organization.as_uuid())
    .bind(task.project.as_uuid())
    .bind(task.task.as_uuid())
    .bind(revision.get())
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let route = EffectRoute {
        organization: task.organization,
        id: ProviderEffectId::from_uuid(id).map_err(internal)?,
    };
    enter_provider_effect_work(tx, route)
        .await
        .map_err(context_error)?;
    let due = sqlx::query_scalar::<_, OffsetDateTime>(
        "UPDATE linex.provider_effects SET disposition='pending'
         WHERE organization_id=$1 AND id=$2 AND kind='merge_pull_request' AND disposition='deferred'
           AND lease_owner IS NULL AND fence=0 AND attempts=0 RETURNING available_at",
    )
    .bind(task.organization.as_uuid())
    .bind(id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    publish_due(tx, route, Some(due)).await
}

async fn merge_observation_revision(
    tx: &mut Tx<'_>,
    organization: OrganizationId,
    id: DomainEventId,
) -> Result<i64, WorkflowFailure> {
    sqlx::query_scalar(
        "SELECT pr.task_revision FROM linex.task_transition_intents i
         JOIN linex.task_events e ON (e.organization_id,e.project_id,e.task_id,e.revision)=
                                    (i.organization_id,i.project_id,i.task_id,i.task_revision)
         JOIN linex.task_commands c ON c.kind='merge'
           AND (c.organization_id,c.project_id,c.task_id,c.id)=(e.organization_id,e.project_id,e.task_id,e.command_id)
         JOIN LATERAL (
             SELECT g.task_revision,g.head_sha FROM linex.task_git_observations g
             WHERE (g.organization_id,g.project_id,g.task_id)=(i.organization_id,i.project_id,i.task_id)
               AND g.task_revision<=i.task_revision
               AND g.branch_lineage_id=(
                 SELECT a.branch_lineage_id FROM linex.task_transition_intents a
                 WHERE (a.organization_id,a.project_id,a.task_id)=(i.organization_id,i.project_id,i.task_id)
                   AND a.kind='prepare_attempt' AND a.task_revision<=i.task_revision
                 ORDER BY a.task_revision DESC LIMIT 1
               )
             ORDER BY g.task_revision DESC LIMIT 1
         ) pr ON pr.head_sha=c.head_sha
         WHERE i.organization_id=$1 AND i.id=$2 AND i.kind='merge_pull_request'",
    )
    .bind(organization.as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(WorkflowFailure::Conflict)
}

async fn publish_due(
    tx: &mut Tx<'_>,
    route: EffectRoute,
    due: Option<OffsetDateTime>,
) -> Result<(), WorkflowFailure> {
    sqlx::query(
        "UPDATE linex.task_sync_health h SET disposition=e.disposition,last_code=e.last_code
         FROM linex.provider_effects e WHERE h.organization_id=$1 AND h.effect_id=$2
         AND (e.organization_id,e.id)=(h.organization_id,h.effect_id)
         AND (h.disposition,h.last_code) IS DISTINCT FROM (e.disposition,e.last_code)",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let changed = sqlx::query(
        "UPDATE linex.provider_effect_dispatch SET due_at=$3 WHERE organization_id=$1 AND effect_id=$2",
    )
    .bind(route.organization.as_uuid()).bind(route.id.as_uuid()).bind(due)
    .execute(&mut **tx).await.map_err(db)?;
    if changed.rows_affected() == 1 {
        Ok(())
    } else {
        Err(WorkflowFailure::Conflict)
    }
}

struct AttemptFact<'a> {
    kind: &'static str,
    outcome: Option<&'static str>,
    result_id: Option<&'a ExternalId>,
    rate: Option<&'a RateObservation>,
}

impl AttemptFact<'_> {
    const fn marker(kind: &'static str) -> Self {
        Self {
            kind,
            outcome: None,
            result_id: None,
            rate: None,
        }
    }
}

async fn append_fact(
    tx: &mut Tx<'_>,
    lease: EffectLease,
    fact: AttemptFact<'_>,
) -> Result<(), WorkflowFailure> {
    sqlx::query(
        "INSERT INTO linex.provider_effect_attempts
         (organization_id,effect_id,fence,fact,outcome,result_id,reset_at,retry_after,recorded_at)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,clock_timestamp())",
    )
    .bind(lease.route.organization.as_uuid())
    .bind(lease.route.id.as_uuid())
    .bind(lease.fence)
    .bind(fact.kind)
    .bind(fact.outcome)
    .bind(fact.result_id.map(ExternalId::as_str))
    .bind(
        fact.rate
            .and_then(|r| r.reset_at)
            .map(linex_domain::UtcTimestamp::as_offset_datetime),
    )
    .bind(fact.rate.and_then(|r| r.retry_after_seconds).map(i64::from))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

async fn claim(
    tx: &mut Tx<'_>,
    route: EffectRoute,
    owner: DomainEventId,
    kind: EffectKind,
) -> Result<Option<(EffectLease, AdmissionMode)>, WorkflowFailure> {
    let Some(row) = sqlx::query(
        "SELECT payload_version,attempts,send_pending FROM linex.provider_effects
         WHERE organization_id=$1 AND id=$2 AND kind=$3 AND disposition IN ('pending','uncertain')
           AND COALESCE(lease_until,available_at)<=clock_timestamp() FOR UPDATE SKIP LOCKED",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .bind(kind.as_str())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    else {
        return Ok(None);
    };
    lock_dispatch(tx, route).await?;
    let attempts: i16 = row.try_get("attempts").map_err(internal)?;
    let send_pending: bool = row.try_get("send_pending").map_err(internal)?;
    let merge = kind == EffectKind::MergePullRequest;
    let code = if row.try_get::<i32, _>("payload_version").map_err(internal)? != EFFECT_VERSION {
        Some(DeliveryCode::UnsupportedVersion)
    } else if attempts >= MAX_ATTEMPTS && !(merge && send_pending) {
        Some(DeliveryCode::Exhausted)
    } else {
        None
    };
    if let Some(code) = code {
        sqlx::query(
            "UPDATE linex.provider_effects SET disposition='dead_letter',last_code=$3,
             lease_owner=NULL,lease_until=NULL WHERE organization_id=$1 AND id=$2",
        )
        .bind(route.organization.as_uuid())
        .bind(route.id.as_uuid())
        .bind(code.as_str())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        publish_due(tx, route, None).await?;
        return Ok(None);
    }
    let mode = if send_pending {
        AdmissionMode::Observe
    } else {
        AdmissionMode::Send
    };
    let (fence, until): (i64, OffsetDateTime) = sqlx::query_as(
        "UPDATE linex.provider_effects SET fence=fence+1,attempts=attempts+$5,lease_owner=$3,
         lease_until=clock_timestamp()+make_interval(secs=>$4)
         WHERE organization_id=$1 AND id=$2 AND COALESCE(lease_until,available_at)<=clock_timestamp()
         RETURNING fence,lease_until",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .bind(owner.as_uuid())
    .bind(LEASE_SECONDS)
    .bind(i16::from(!merge))
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let lease = EffectLease {
        route,
        owner,
        fence,
    };
    append_fact(tx, lease, AttemptFact::marker("claim")).await?;
    publish_due(tx, route, Some(until)).await?;
    Ok(Some((lease, mode)))
}

async fn lock_effect(
    tx: &mut Tx<'_>,
    lease: EffectLease,
) -> Result<Option<PgRow>, WorkflowFailure> {
    sqlx::query(
        "SELECT attempts,send_pending,comment_id,action_id,kind FROM linex.provider_effects
         WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4
            AND disposition IN ('pending','uncertain') FOR UPDATE",
    )
    .bind(lease.route.organization.as_uuid())
    .bind(lease.route.id.as_uuid())
    .bind(lease.owner.as_uuid())
    .bind(lease.fence)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)
}

async fn task_route(
    p: &PostgresPersistence,
    lease: EffectLease,
) -> Result<Option<(TaskRoute, i64)>, WorkflowFailure> {
    let mut tx = begin_provider_effect(&p.pool, lease.route)
        .await
        .map_err(context_error)?;
    let row = sqlx::query_as::<_, (uuid::Uuid, uuid::Uuid, i64)>(
        "SELECT project_id,task_id,task_revision FROM linex.provider_effects
         WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4
           AND kind='plane_completed' AND payload_version=$5 AND lease_until>clock_timestamp()",
    )
    .bind(lease.route.organization.as_uuid())
    .bind(lease.route.id.as_uuid())
    .bind(lease.owner.as_uuid())
    .bind(lease.fence)
    .bind(EFFECT_VERSION)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    row.map(|(project, task, revision)| {
        Ok((
            TaskRoute {
                organization: lease.route.organization,
                project: ProjectId::from_uuid(project).map_err(internal)?,
                task: TaskId::from_uuid(task).map_err(internal)?,
            },
            revision,
        ))
    })
    .transpose()
}

async fn current_resource(
    tx: &mut Tx<'_>,
    route: TaskRoute,
    lease: EffectLease,
    revision: i64,
) -> Result<Result<Resource, DeliveryCode>, WorkflowFailure> {
    scope_provider_effect(tx, lease.route)
        .await
        .map_err(context_error)?;
    let issuer_current = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (
            SELECT 1 FROM linex.task_events e
            WHERE e.organization_id=$1 AND e.project_id=$2 AND e.task_id=$3 AND e.revision=$4
              AND e.lifecycle_state='completed' AND e.reason_code='merged' AND e.origin='github'
        )",
    )
    .bind(route.organization.as_uuid())
    .bind(route.project.as_uuid())
    .bind(route.task.as_uuid())
    .bind(revision)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if !issuer_current {
        return Ok(Err(DeliveryCode::Obsolete));
    }
    let binding = sqlx::query_as::<_, (uuid::Uuid, String, String, String)>(
        "SELECT t.plane_connection_id,t.plane_workspace,t.plane_project_id,t.plane_work_item_id
         FROM linex.tasks t
         JOIN linex.project_provider_mappings m ON (m.organization_id,m.project_id)=(t.organization_id,t.project_id)
           AND (m.plane_connection_id,m.plane_workspace,m.plane_project_id)=
               (t.plane_connection_id,t.plane_workspace,t.plane_project_id)
         JOIN linex.plane_connections c ON (c.organization_id,c.id)=(t.organization_id,t.plane_connection_id)
         WHERE t.organization_id=$1 AND t.project_id=$2 AND t.id=$3
           AND m.lifecycle_state IN ('enabled','disabled') AND c.removed_at IS NULL
           AND c.current_version_id IS NOT NULL
         FOR SHARE OF c",
    ).bind(route.organization.as_uuid()).bind(route.project.as_uuid()).bind(route.task.as_uuid())
    .fetch_optional(&mut **tx).await.map_err(db)?;
    let Some((connection, workspace, project, item)) = binding else {
        return Ok(Err(DeliveryCode::MissingScope));
    };
    Ok(Ok(Resource {
        scope: ResourceScope {
            organization_id: route.organization,
            connection_id: ProviderConnectionId::from_uuid(connection).map_err(internal)?,
            namespace: ExternalId::new(format!("{workspace}/{project}")).map_err(internal)?,
        },
        id: ExternalId::new(item).map_err(internal)?,
    }))
}

async fn admit(
    p: &PostgresPersistence,
    lease: EffectLease,
    mode: AdmissionMode,
) -> Result<Admission, WorkflowFailure> {
    let Some((route, revision)) = task_route(p, lease).await? else {
        return Ok(Admission::LeaseLost);
    };
    let (mut tx, scope) = match begin_observation(p, lease.route.manager_context(), route).await {
        Ok(started) => started,
        Err(WorkflowFailure::Access(
            TenancyFailure::Forbidden
            | TenancyFailure::NotFound
            | TenancyFailure::OrganizationSuspended,
        )) => {
            return Ok(Admission::Blocked(DeliveryCode::Forbidden));
        }
        Err(error) => return Err(error),
    };
    let current = status(&task(&mut tx, scope, route.task).await?)?;
    if current.revision.get() != revision
        || current.lifecycle != linex_domain::workflow::TaskLifecycle::Completed
    {
        return Ok(Admission::Blocked(DeliveryCode::Obsolete));
    }
    let resource = match current_resource(&mut tx, route, lease, revision).await? {
        Ok(resource) => resource,
        Err(code) => return Ok(Admission::Blocked(code)),
    };
    enter_provider_effect_work(&mut tx, lease.route)
        .await
        .map_err(context_error)?;
    let Some(row) = lock_effect(&mut tx, lease).await? else {
        return Ok(Admission::LeaseLost);
    };
    let matches_mode = row.try_get::<bool, _>("send_pending").map_err(internal)?
        == (mode == AdmissionMode::Observe);
    if !matches_mode {
        return Ok(Admission::LeaseLost);
    }
    // A separate guarded statement observes wall-clock time after every lock.
    let admitted = sqlx::query_scalar::<_, bool>(
        "UPDATE linex.provider_effects SET send_pending=true
         WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4
           AND lease_until>clock_timestamp() RETURNING true",
    )
    .bind(lease.route.organization.as_uuid())
    .bind(lease.route.id.as_uuid())
    .bind(lease.owner.as_uuid())
    .bind(lease.fence)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    if admitted != Some(true) {
        return Ok(Admission::LeaseLost);
    }
    if mode == AdmissionMode::Send {
        append_fact(&mut tx, lease, AttemptFact::marker("send")).await?;
    }
    let known_comment = row
        .try_get::<Option<String>, _>("comment_id")
        .map_err(internal)?
        .map(ExternalId::new)
        .transpose()
        .map_err(internal)?;
    tx.commit().await.map_err(db)?;
    Ok(Admission::Ready(CompletionComment {
        resource,
        known_comment,
    }))
}

async fn lock_dispatch(tx: &mut Tx<'_>, route: EffectRoute) -> Result<(), WorkflowFailure> {
    sqlx::query_scalar::<_, uuid::Uuid>(
        "SELECT effect_id FROM linex.provider_effect_dispatch
         WHERE organization_id=$1 AND effect_id=$2 FOR UPDATE",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

async fn receipt(
    tx: &mut Tx<'_>,
    lease: EffectLease,
    receipt: ExternalId,
) -> Result<bool, WorkflowFailure> {
    if lock_effect(tx, lease).await?.is_none() {
        return Ok(false);
    }
    let stored = sqlx::query(
        "UPDATE linex.provider_effects SET comment_id=$5
         WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4
           AND kind='plane_completed'
           AND send_pending AND comment_id IS NULL AND lease_until>clock_timestamp()",
    )
    .bind(lease.route.organization.as_uuid())
    .bind(lease.route.id.as_uuid())
    .bind(lease.owner.as_uuid())
    .bind(lease.fence)
    .bind(receipt.as_str())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    if stored.rows_affected() != 1 {
        return Ok(false);
    }
    append_fact(
        tx,
        lease,
        AttemptFact {
            kind: "receipt",
            outcome: None,
            result_id: Some(&receipt),
            rate: None,
        },
    )
    .await?;
    Ok(true)
}

async fn finish(
    tx: &mut Tx<'_>,
    lease: EffectLease,
    result: DeliveryResult,
) -> Result<bool, WorkflowFailure> {
    let Some(row) = lock_effect(tx, lease).await? else {
        return Ok(false);
    };
    lock_dispatch(tx, lease.route).await?;
    let attempts = row.try_get("attempts").map_err(internal)?;
    let unresolved: bool = row.try_get("send_pending").map_err(internal)?;
    let kind: &str = row.try_get("kind").map_err(internal)?;
    let merge_wait = matches!(result, DeliveryResult::MergeWait { .. });
    if merge_wait && kind != EffectKind::MergePullRequest.as_str() {
        return Err(WorkflowFailure::Conflict);
    }
    if !unresolved && !merge_wait && !matches!(result, DeliveryResult::Blocked(_)) {
        return Ok(false);
    }
    let (result_id, action, rate, outcome) = match &result {
        DeliveryResult::Confirmed(id) => {
            let known: Option<&str> = row.try_get("comment_id").map_err(internal)?;
            if kind != EffectKind::PlaneCompleted.as_str()
                || known.is_some_and(|known| known != id.as_str())
            {
                return Err(WorkflowFailure::Conflict);
            }
            (Some(id), None, None, "confirmed")
        }
        DeliveryResult::MergeConfirmed(id) => {
            let known: Option<&str> = row.try_get("action_id").map_err(internal)?;
            if kind != EffectKind::MergePullRequest.as_str()
                || known.is_some_and(|known| known != id.as_str())
            {
                return Err(WorkflowFailure::Conflict);
            }
            (None, Some(id), None, "confirmed")
        }
        DeliveryResult::Rejected { code, rate } | DeliveryResult::MergeWait { code, rate } => {
            (None, None, Some(rate), code.as_str())
        }
        DeliveryResult::Uncertain { code, rate, action } => {
            (None, action.as_ref(), Some(rate), code.as_str())
        }
        DeliveryResult::Blocked(code) => (None, None, None, code.as_str()),
    };
    let delivery = decide_delivery(attempts, unresolved, &result);
    let keep_schedule = delivery.disposition.is_due()
        || rate.is_some_and(|rate| rate.reset_at.is_some() || rate.retry_after_seconds.is_some());
    let next = if keep_schedule {
        Some(
            retry_at(
                now(tx).await?,
                lease.route.id,
                attempts,
                &result.retry_rate(),
            )
            .ok_or_else(|| internal(()))?
            .as_offset_datetime(),
        )
    } else {
        None
    };
    let stored = sqlx::query(
        "UPDATE linex.provider_effects
         SET disposition=$5,last_code=$6,send_pending=$7,comment_id=COALESCE($8,comment_id),
             action_id=COALESCE(action_id,$9),available_at=COALESCE($10,available_at),
             lease_owner=NULL,lease_until=NULL
         WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4
           AND lease_until>clock_timestamp()",
    )
    .bind(lease.route.organization.as_uuid())
    .bind(lease.route.id.as_uuid())
    .bind(lease.owner.as_uuid())
    .bind(lease.fence)
    .bind(delivery.disposition.as_str())
    .bind(delivery.code.map(DeliveryCode::as_str))
    .bind(delivery.send_pending)
    .bind(result_id.map(ExternalId::as_str))
    .bind(action.map(ExternalId::as_str))
    .bind(next)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    if stored.rows_affected() != 1 {
        return Ok(false);
    }
    append_fact(
        tx,
        lease,
        AttemptFact {
            kind: "finish",
            outcome: Some(outcome),
            result_id: result_id.or(action),
            rate,
        },
    )
    .await?;
    let due = next.filter(|_| delivery.disposition.is_due());
    publish_due(tx, lease.route, due).await?;
    Ok(true)
}

async fn due_in_lane(
    repository: &PostgresPersistence,
    kind: EffectKind,
) -> Result<Vec<EffectRoute>, WorkflowFailure> {
    let mut tx = begin_provider_effect_dispatch(&repository.pool)
        .await
        .map_err(context_error)?;
    let routes = sqlx::query_as::<_, (uuid::Uuid, uuid::Uuid)>(
        "SELECT organization_id,effect_id FROM linex.provider_effect_dispatch
         WHERE kind=$1 AND due_at<=clock_timestamp() ORDER BY due_at,effect_id LIMIT $2",
    )
    .bind(kind.as_str())
    .bind(DISPATCH_LIMIT)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    routes
        .into_iter()
        .map(|(organization, id)| {
            Ok(EffectRoute {
                organization: OrganizationId::from_uuid(organization).map_err(internal)?,
                id: ProviderEffectId::from_uuid(id).map_err(internal)?,
            })
        })
        .collect()
}

impl OutboxRepository for PostgresPersistence {
    fn due_effects(&self) -> BoxFuture<'_, Result<Vec<EffectRoute>, WorkflowFailure>> {
        Box::pin(due_in_lane(self, EffectKind::PlaneCompleted))
    }

    fn claim_effect(
        &self,
        route: EffectRoute,
        owner: DomainEventId,
    ) -> BoxFuture<'_, Result<Option<(EffectLease, AdmissionMode)>, WorkflowFailure>> {
        Box::pin(async move {
            let mut tx = begin_provider_effect(&self.pool, route)
                .await
                .map_err(context_error)?;
            let claimed = claim(&mut tx, route, owner, EffectKind::PlaneCompleted).await?;
            tx.commit().await.map_err(db)?;
            Ok(claimed)
        })
    }

    fn admit_effect(
        &self,
        lease: EffectLease,
        mode: AdmissionMode,
    ) -> BoxFuture<'_, Result<Admission, WorkflowFailure>> {
        Box::pin(admit(self, lease, mode))
    }

    fn record_comment_receipt(
        &self,
        lease: EffectLease,
        comment: ExternalId,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>> {
        Box::pin(async move {
            let mut tx = begin_provider_effect(&self.pool, lease.route)
                .await
                .map_err(context_error)?;
            let stored = receipt(&mut tx, lease, comment).await?;
            tx.commit().await.map_err(db)?;
            Ok(stored)
        })
    }

    fn finish_effect(
        &self,
        lease: EffectLease,
        result: DeliveryResult,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>> {
        Box::pin(async move {
            if matches!(result, DeliveryResult::MergeConfirmed(_)) {
                return Err(WorkflowFailure::Conflict);
            }
            let mut tx = begin_provider_effect(&self.pool, lease.route)
                .await
                .map_err(context_error)?;
            let finished = finish(&mut tx, lease, result).await?;
            tx.commit().await.map_err(db)?;
            Ok(finished)
        })
    }
}

impl linex_application::workflow::outbox::EffectHealthRepository for PostgresPersistence {
    fn effect_health(
        &self,
        grant: linex_application::AuthorizationGrant<linex_application::ViewProjectSourceContent>,
        route: EffectRoute,
    ) -> BoxFuture<
        '_,
        Result<Option<linex_application::workflow::outbox::EffectHealth>, WorkflowFailure>,
    > {
        Box::pin(async move {
            if grant.scope().organization_id() != route.organization {
                return Err(TenancyFailure::NotFound.into());
            }
            let (mut tx, scope) = super::begin(self, grant, true).await?;
            enter_provider_effect_work(&mut tx, route)
                .await
                .map_err(context_error)?;
            let state = sqlx::query_scalar::<_, String>(
                "SELECT disposition FROM linex.provider_effects WHERE organization_id=$1 AND id=$2 AND project_id=$3",
            )
            .bind(scope.org.as_uuid()).bind(route.id.as_uuid()).bind(scope.project.as_uuid())
            .fetch_optional(&mut *tx).await.map_err(db)?;
            tx.commit().await.map_err(db)?;
            state
                .map(|value| {
                    let disposition =
                        DeliveryDisposition::parse(&value).ok_or_else(|| internal(()))?;
                    Ok(linex_application::workflow::outbox::EffectHealth {
                        disposition,
                        sync: disposition.sync_health(),
                    })
                })
                .transpose()
        })
    }
}
