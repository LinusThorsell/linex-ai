use linex_application::{
    codex_credentials::execution::{credential_pause, queued_scheduling},
    workflow::{
        WorkflowFailure,
        transitions::{TaskObservation, TaskRoute, VerifiedTaskSignal},
    },
};
use linex_domain::{
    CorrelationId, OrganizationId, ProjectId, TaskId, UtcTimestamp,
    workflow::{PauseReason, TaskScheduling},
};
use sqlx::{Acquire, Row};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    PostgresPersistence, Scope, Tx, db, internal, now, status, task,
    transitions::observations::{apply_observation_in_transaction, project_is_enabled},
};
use crate::{codex_credentials::head, connections::context_error, context};

const BATCH: i64 = 16;

const QUEUE_PAGE: &str = include_str!("codex_queue_page.sql");

pub(crate) async fn enqueue(
    tx: &mut Tx<'_>,
    organization: OrganizationId,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO linex.codex_queue_reconciliation (organization_id, due_at)
         VALUES ($1, clock_timestamp())
         ON CONFLICT (organization_id) DO UPDATE SET due_at = EXCLUDED.due_at,
             scan_started_at = NULL, after_task = NULL",
    )
    .bind(organization.as_uuid())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(super) async fn gate(
    tx: &mut Tx<'_>,
    scope: Scope,
) -> Result<Option<TaskScheduling>, WorkflowFailure> {
    #[cfg(test)]
    if sqlx::query_scalar("SELECT pg_catalog.to_regclass('linex.codex_use_state') IS NULL")
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?
    {
        return Ok(None);
    }
    let at = now(tx).await?;
    // The claim may be attributed to a Developer. Read under a temporary
    // Manager scope and restore the original scope before writing the task.
    let mut system = tx.begin().await.map_err(db)?;
    context::enter_merge_settings_read(&mut system, scope.org, scope.correlation)
        .await
        .map_err(context_error)?;
    let pause = organization_gate(&mut system, scope.org, at).await?;
    system.rollback().await.map_err(db)?;
    Ok(pause)
}

async fn organization_gate(
    tx: &mut Tx<'_>,
    organization: OrganizationId,
    at: UtcTimestamp,
) -> Result<Option<TaskScheduling>, WorkflowFailure> {
    let metadata = head(tx, organization).await?;
    Ok(match metadata.current {
        Some(active) => credential_pause(active.health, active.rate, at),
        // An existing head with no version records explicit removal. Initial
        // credential setup remains part of project readiness.
        None if metadata.revision > 1 => Some(TaskScheduling::paused(
            PauseReason::CredentialUnhealthy,
            None,
        )),
        None => None,
    })
}

impl PostgresPersistence {
    /// Processes at most one bounded task page per due tenant. Row locks and
    /// the durable scan cursor make cancellation or takeover safe.
    ///
    /// # Errors
    /// Returns a safe failure when dispatch or a tenant transaction fails.
    pub async fn reconcile_codex_queue(&self) -> Result<(), WorkflowFailure> {
        let mut dispatch = context::begin_codex_queue_dispatch(&self.pool)
            .await
            .map_err(context_error)?;
        let organizations = sqlx::query_scalar::<_, Uuid>(
            "SELECT organization_id FROM linex.codex_queue_reconciliation
             WHERE due_at <= statement_timestamp() ORDER BY due_at, organization_id LIMIT $1",
        )
        .bind(BATCH)
        .fetch_all(&mut *dispatch)
        .await
        .map_err(db)?;
        dispatch.commit().await.map_err(db)?;
        let mut result = Ok(());
        for organization in organizations {
            let organization = OrganizationId::from_uuid(organization).map_err(internal)?;
            if let Err(failure) = reconcile_tenant(self, organization).await {
                result = Err(failure);
            }
        }
        result
    }
}

async fn reconcile_tenant(
    persistence: &PostgresPersistence,
    organization: OrganizationId,
) -> Result<(), WorkflowFailure> {
    let correlation = CorrelationId::generate();
    let mut tx = context::begin_codex_queue_tenant(&persistence.pool, organization, correlation)
        .await
        .map_err(context_error)?;
    let active = sqlx::query_scalar::<_, bool>(
        "SELECT lifecycle_state = 'active' FROM linex.organizations WHERE id = $1 FOR SHARE",
    )
    .bind(organization.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
        == Some(true);
    let Some((started, after)) = sqlx::query_as::<_, (Option<OffsetDateTime>, Option<Uuid>)>(
        "SELECT scan_started_at, after_task FROM linex.codex_queue_reconciliation
         WHERE organization_id = $1 AND due_at <= clock_timestamp() FOR UPDATE SKIP LOCKED",
    )
    .bind(organization.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    else {
        return Ok(());
    };
    let started = started
        .map(UtcTimestamp::from_offset_datetime)
        .transpose()
        .map_err(internal)?
        .unwrap_or(now(&mut tx).await?);
    let (due, after) = if active {
        reconcile_page(&mut tx, organization, correlation, started, after).await?
    } else {
        (None, None)
    };
    sqlx::query(
        "UPDATE linex.codex_queue_reconciliation SET after_task = $2, scan_started_at = $3, due_at = $4
         WHERE organization_id = $1",
    ).bind(organization.as_uuid()).bind(after)
        .bind(after.map(|_| started.as_offset_datetime())).bind(due.map(UtcTimestamp::as_offset_datetime))
        .execute(&mut *tx).await.map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(())
}

async fn reconcile_page(
    tx: &mut Tx<'_>,
    organization: OrganizationId,
    correlation: CorrelationId,
    started: UtcTimestamp,
    after: Option<Uuid>,
) -> Result<(Option<UtcTimestamp>, Option<Uuid>), WorkflowFailure> {
    let pause = organization_gate(tx, organization, started).await?;
    let tasks = sqlx::query(QUEUE_PAGE)
        .bind(organization.as_uuid())
        .bind(after)
        .bind(BATCH)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
    let mut last = None;
    for row in &tasks {
        let id = row.try_get("id").map_err(internal)?;
        last = Some(id);
        let scope = Scope {
            org: organization,
            project: ProjectId::from_uuid(row.try_get("project_id").map_err(internal)?)
                .map_err(internal)?,
            actor: None,
            correlation,
            generation: 0,
            basis: "manager",
        };
        reconcile_task(tx, scope, TaskId::from_uuid(id).map_err(internal)?, pause).await?;
    }
    if tasks.len() == usize::try_from(BATCH).map_err(internal)? {
        return Ok((Some(now(tx).await?), last));
    }
    Ok((pause.and_then(|reason| reason.until), None))
}

async fn reconcile_task(
    tx: &mut Tx<'_>,
    scope: Scope,
    id: TaskId,
    pause: Option<TaskScheduling>,
) -> Result<(), WorkflowFailure> {
    sqlx::query("SELECT pg_catalog.set_config('linex.workflow_project', $1, true)")
        .bind(scope.project.to_string())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    let available = sqlx::query_scalar::<_, bool>(
        "SELECT ordinary_access FROM linex.projects WHERE organization_id = $1 AND id = $2 FOR UPDATE",
    ).bind(scope.org.as_uuid()).bind(scope.project.as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?;
    if available != Some(true) {
        return Ok(());
    }
    let current = status(&task(tx, scope, id).await?)?;
    if !matches!(
        current.lifecycle,
        linex_domain::workflow::TaskLifecycle::Queued
            | linex_domain::workflow::TaskLifecycle::RevisionQueued
    ) {
        return Ok(());
    }
    let available = super::secrets::queued_settings_ready(tx, scope, id).await?;
    let next = if available {
        let baseline = if current.scheduling.reason == Some(PauseReason::SecretUnavailable) {
            TaskScheduling::ELIGIBLE
        } else {
            current.scheduling
        };
        queued_scheduling(baseline, project_is_enabled(tx, scope).await?, pause)
    } else {
        TaskScheduling::paused(PauseReason::SecretUnavailable, None)
    };
    if current.scheduling != next {
        let observation = TaskObservation {
            route: TaskRoute {
                organization: scope.org,
                project: scope.project,
                task: id,
            },
            expected_revision: current.revision,
            signal: VerifiedTaskSignal::Scheduling(next),
        };
        apply_observation_in_transaction(tx, scope, observation, None, None).await?;
    }
    Ok(())
}
