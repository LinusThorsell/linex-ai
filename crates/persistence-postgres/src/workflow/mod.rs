//! Explicit workflow transactions.
pub(crate) mod codex_queue;
use linex_application::workflow::require_workflow_access;
mod execution;
mod jobs;
mod operations;
mod outbox;
mod queries;
#[cfg(test)]
pub(crate) use queries::explain_list;
mod records;
mod secrets;
mod transitions;
use crate::{
    PostgresPersistence,
    connections::context_error,
    context::{begin_active_tenant, begin_platform},
};
use linex_application::{
    AuthorizationBasis, AuthorizationGrant, BoxFuture, Capability, PlatformAdminContext,
    PlatformScope, StartTask, TenancyFailure, ViewProjectOperationalStatus,
    ViewProjectSourceContent,
    workflow::{
        CommandRecord, CorrectionTarget, DeliveryProvider, DeliveryRecord, ExecutionCorrection,
        ExecutionPinFacts, ExecutionSeed, ExecutionWrite, PlatformWorkflowRepository, TaskSeed,
        TaskStatus, WorkflowFailure, WorkflowRepository, valid_identifier, validate_execution_pin,
        validate_execution_write, validate_snapshot,
    },
};
use linex_domain::{
    AdministrativeReason, CorrelationId, DomainEventId, ExecutionId, OrganizationId, ProjectId,
    Revision, TaskId, UserId, UtcTimestamp,
    workflow::{
        AssignmentFact, ExecutionAppend, ExecutionFact, ExecutionFactKind, ExecutionPhase,
        ExecutionProjection, HistoryError, PauseReason, SchedulingStatus, TaskLifecycle,
        TaskScheduling, WorkflowOrigin, append_projection, reconstruct_execution,
    },
};
pub(crate) use records::append_delivery_reference;
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};
pub(crate) use transitions::{consume_project_barrier, observe_plane, suspend_organization};
type Tx<'a> = Transaction<'a, Postgres>;
fn internal<T>(_: T) -> WorkflowFailure {
    TenancyFailure::Internal.into()
}
#[allow(
    clippy::needless_pass_by_value,
    reason = "map_err consumes and discards the database diagnostic"
)]
fn db(error: sqlx::Error) -> WorkflowFailure {
    match error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .as_deref()
    {
        Some("23505" | "23503") => WorkflowFailure::Conflict,
        Some("23514" | "22001" | "22021") => HistoryError::InvalidInput.into(),
        _ => TenancyFailure::Unavailable.into(),
    }
}
fn timestamp(row: &PgRow, key: &str) -> Result<UtcTimestamp, WorkflowFailure> {
    UtcTimestamp::from_offset_datetime(row.try_get(key).map_err(internal)?).map_err(internal)
}
fn optional_timestamp(row: &PgRow, key: &str) -> Result<Option<UtcTimestamp>, WorkflowFailure> {
    row.try_get::<Option<time::OffsetDateTime>, _>(key)
        .map_err(internal)?
        .map(UtcTimestamp::from_offset_datetime)
        .transpose()
        .map_err(internal)
}
#[derive(Clone, Copy)]
struct Scope {
    org: OrganizationId,
    project: ProjectId,
    actor: Option<UserId>,
    correlation: CorrelationId,
    generation: i64,
    basis: &'static str,
}
async fn begin<C: Capability>(
    p: &PostgresPersistence,
    g: AuthorizationGrant<C>,
    source: bool,
) -> Result<(Tx<'_>, Scope), WorkflowFailure> {
    if g.platform_context().is_some() {
        return Err(TenancyFailure::Forbidden.into());
    }
    let org = g.scope().organization_id();
    let project = g.scope().project_id().ok_or(TenancyFailure::Forbidden)?;
    let mut tx = begin_active_tenant(&p.pool, g.tenant_context())
        .await
        .map_err(context_error)?;
    let row=sqlx::query("SELECT lifecycle_state,authorization_generation FROM linex.organizations WHERE id=$1 FOR UPDATE").bind(org.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?.ok_or(TenancyFailure::NotFound)?;
    if row
        .try_get::<String, _>("lifecycle_state")
        .map_err(internal)?
        != "active"
    {
        return Err(TenancyFailure::OrganizationSuspended.into());
    }
    #[cfg(test)]
    crate::context::pause_after_organization_lock(org).await;
    let membership = match g.basis() {
        AuthorizationBasis::OrganizationOwner { membership_id, .. }
        | AuthorizationBasis::ProjectRoleAssignment { membership_id, .. } => membership_id,
        AuthorizationBasis::PlatformAdministrator => return Err(TenancyFailure::Forbidden.into()),
    };
    let authority=sqlx::query("SELECT m.role AS membership_role,a.role AS project_role FROM linex.organization_memberships m LEFT JOIN linex.project_role_assignments a ON a.organization_id=m.organization_id AND a.organization_membership_id=m.id AND a.project_id=$4 WHERE m.organization_id=$1 AND m.user_id=$2 AND m.id=$3")
        .bind(org.as_uuid()).bind(g.actor_user_id().as_uuid()).bind(membership.as_uuid()).bind(project.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?.ok_or(TenancyFailure::Forbidden)?;
    let owner = authority
        .try_get::<String, _>("membership_role")
        .map_err(internal)?
        == "owner";
    let role = authority
        .try_get::<Option<String>, _>("project_role")
        .map_err(internal)?;
    let current_role = match role.as_deref() {
        Some("operator") => Some(linex_domain::ProjectRole::Operator),
        Some("developer") => Some(linex_domain::ProjectRole::Developer),
        Some("viewer") => Some(linex_domain::ProjectRole::Viewer),
        None => None,
        _ => return Err(internal(())),
    };
    let basis = require_workflow_access(owner, current_role, source)?;
    let query = if source {
        sqlx::query_scalar::<_, bool>(
            "SELECT ordinary_access FROM linex.projects WHERE organization_id=$1 AND id=$2 FOR UPDATE",
        )
    } else {
        sqlx::query_scalar::<_, bool>(
            "SELECT ordinary_access FROM linex.projects WHERE organization_id=$1 AND id=$2",
        )
    };
    let available = query
        .bind(org.as_uuid())
        .bind(project.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?
        .unwrap_or(false);
    if !available {
        return Err(TenancyFailure::NotFound.into());
    }
    Ok((
        tx,
        Scope {
            org,
            project,
            actor: Some(g.actor_user_id()),
            correlation: g.correlation_id(),
            generation: row.try_get("authorization_generation").map_err(internal)?,
            basis,
        },
    ))
}
async fn now(tx: &mut Tx<'_>) -> Result<UtcTimestamp, WorkflowFailure> {
    let value = sqlx::query_scalar::<_, time::OffsetDateTime>("SELECT clock_timestamp()")
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
    UtcTimestamp::from_offset_datetime(value).map_err(internal)
}
fn status(row: &PgRow) -> Result<TaskStatus, WorkflowFailure> {
    Ok(TaskStatus {
        id: TaskId::from_uuid(row.try_get("id").map_err(internal)?).map_err(internal)?,
        project_id: ProjectId::from_uuid(row.try_get("project_id").map_err(internal)?)
            .map_err(internal)?,
        lifecycle: TaskLifecycle::parse(row.try_get("lifecycle_state").map_err(internal)?)?,
        scheduling: TaskScheduling {
            status: SchedulingStatus::parse(row.try_get("scheduling_status").map_err(internal)?)?,
            reason: row
                .try_get::<Option<String>, _>("pause_reason")
                .map_err(internal)?
                .as_deref()
                .map(PauseReason::parse)
                .transpose()?,
            until: optional_timestamp(row, "pause_until")?,
        }
        .validate(TaskLifecycle::parse(
            row.try_get("lifecycle_state").map_err(internal)?,
        )?)?,
        revision: Revision::new(row.try_get("revision").map_err(internal)?).map_err(internal)?,
        created_at: timestamp(row, "created_at")?,
    })
}
async fn task(tx: &mut Tx<'_>, s: Scope, id: TaskId) -> Result<PgRow, WorkflowFailure> {
    sqlx::query("SELECT id,project_id,lifecycle_state,scheduling_status,pause_reason,pause_until,revision,settings_revision_id,settings_number,plane_connection_id,plane_workspace,plane_project_id,plane_work_item_id,created_at FROM linex.tasks WHERE organization_id=$1 AND project_id=$2 AND id=$3 FOR UPDATE").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(id.as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?.ok_or_else(||TenancyFailure::NotFound.into())
}
async fn check_task(
    tx: &mut Tx<'_>,
    s: Scope,
    id: TaskId,
    expected: Revision,
) -> Result<PgRow, WorkflowFailure> {
    let row = task(tx, s, id).await?;
    let current = status(&row)?;
    if current.revision != expected {
        return Err(HistoryError::Stale.into());
    }
    if current.lifecycle.is_terminal() {
        return Err(HistoryError::Terminal.into());
    }
    Ok(row)
}
async fn task_event(
    tx: &mut Tx<'_>,
    s: Scope,
    t: &TaskStatus,
    reason: &str,
    at: UtcTimestamp,
    command: Option<DomainEventId>,
) -> Result<(), WorkflowFailure> {
    append_task_transition(
        tx,
        s,
        *t,
        t.lifecycle,
        t.scheduling,
        WorkflowOrigin::Manager,
        reason,
        at,
        command,
        None,
    )
    .await?;
    Ok(())
}

#[allow(
    clippy::too_many_arguments,
    reason = "all event and CAS attribution must share the same transaction"
)]
async fn append_task_transition(
    tx: &mut Tx<'_>,
    s: Scope,
    t: TaskStatus,
    lifecycle: TaskLifecycle,
    scheduling: TaskScheduling,
    origin: WorkflowOrigin,
    reason: &str,
    at: UtcTimestamp,
    command: Option<DomainEventId>,
    delivery: Option<DomainEventId>,
) -> Result<(TaskStatus, DomainEventId), WorkflowFailure> {
    let next_revision = Revision::new(
        t.revision
            .get()
            .checked_add(1)
            .ok_or(HistoryError::Inconsistent)?,
    )
    .map_err(internal)?;
    let id = DomainEventId::generate();
    sqlx::query("INSERT INTO linex.task_events(id,organization_id,project_id,task_id,revision,prior_state,lifecycle_state,origin,actor_user_id,reason_code,command_id,correlation_id,recorded_at,scheduling_status,pause_reason,pause_until,delivery_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)")
        .bind(id.as_uuid()).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(t.id.as_uuid()).bind(next_revision.get()).bind(t.lifecycle.as_str()).bind(lifecycle.as_str()).bind(origin.as_str()).bind(s.actor.map(UserId::as_uuid)).bind(reason).bind(command.map(DomainEventId::as_uuid)).bind(s.correlation.as_uuid()).bind(at.as_offset_datetime()).bind(scheduling.status.as_str()).bind(scheduling.reason.map(PauseReason::as_str)).bind(scheduling.until.map(UtcTimestamp::as_offset_datetime)).bind(delivery.map(DomainEventId::as_uuid)).execute(&mut **tx).await.map_err(db)?;
    let count=sqlx::query("UPDATE linex.tasks SET revision=$4,updated_at=$5,lifecycle_state=$7,scheduling_status=$8,pause_reason=$9,pause_until=$10 WHERE organization_id=$1 AND project_id=$2 AND id=$3 AND revision=$6")
        .bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(t.id.as_uuid()).bind(next_revision.get()).bind(at.as_offset_datetime()).bind(t.revision.get()).bind(lifecycle.as_str()).bind(scheduling.status.as_str()).bind(scheduling.reason.map(PauseReason::as_str)).bind(scheduling.until.map(UtcTimestamp::as_offset_datetime)).execute(&mut **tx).await.map_err(db)?.rows_affected();
    if count != 1 {
        return Err(HistoryError::Stale.into());
    }
    Ok((
        TaskStatus {
            revision: next_revision,
            lifecycle,
            scheduling,
            ..t
        },
        id,
    ))
}
async fn audit(
    tx: &mut Tx<'_>,
    s: Scope,
    action: &str,
    target: uuid::Uuid,
) -> Result<(), WorkflowFailure> {
    // Workflow actions use the existing project-attributed audit class. Safe IDs only.
    sqlx::query("INSERT INTO linex.audit_events(id,actor_type,actor_user_id,effective_scope,organization_id,project_id,action,target_type,target_id,after_state,correlation_id,occurred_at) VALUES($1,'authenticated_user',$2,'organization',$3,$5,$4,'project',$5,$6::jsonb,$7,clock_timestamp())")
        .bind(linex_domain::AuditEventId::generate().as_uuid()).bind(s.actor.map(UserId::as_uuid)).bind(s.org.as_uuid()).bind(action).bind(s.project.as_uuid()).bind(serde_json::json!({"record_id":target.to_string()}).to_string()).bind(s.correlation.as_uuid()).execute(&mut **tx).await.map_err(db)?;
    Ok(())
}
impl WorkflowRepository for PostgresPersistence {
    fn create_task(
        &self,
        g: AuthorizationGrant<StartTask>,
        seed: TaskSeed,
    ) -> BoxFuture<'_, Result<TaskStatus, WorkflowFailure>> {
        Box::pin(self.workflow_create_task(g, seed))
    }
    fn record_delivery(
        &self,
        g: AuthorizationGrant<StartTask>,
        r: DeliveryRecord,
    ) -> BoxFuture<'_, Result<DomainEventId, WorkflowFailure>> {
        Box::pin(self.workflow_delivery(g, r))
    }
    fn record_command(
        &self,
        g: AuthorizationGrant<StartTask>,
        r: CommandRecord,
    ) -> BoxFuture<'_, Result<DomainEventId, WorkflowFailure>> {
        Box::pin(self.workflow_command(g, r))
    }
    fn create_execution(
        &self,
        g: AuthorizationGrant<StartTask>,
        seed: ExecutionSeed,
    ) -> BoxFuture<'_, Result<ExecutionProjection, WorkflowFailure>> {
        Box::pin(self.workflow_create_execution(g, seed))
    }
    fn append_execution(
        &self,
        g: AuthorizationGrant<StartTask>,
        write: ExecutionWrite,
    ) -> BoxFuture<'_, Result<ExecutionProjection, WorkflowFailure>> {
        Box::pin(self.workflow_append(g, write))
    }
    fn reconstruct_execution(
        &self,
        g: AuthorizationGrant<ViewProjectSourceContent>,
        task: TaskId,
        execution: ExecutionId,
    ) -> BoxFuture<'_, Result<ExecutionProjection, WorkflowFailure>> {
        Box::pin(self.workflow_reconstruct(g, task, execution))
    }
    fn correct_execution(
        &self,
        g: AuthorizationGrant<StartTask>,
        c: ExecutionCorrection,
    ) -> BoxFuture<'_, Result<(), WorkflowFailure>> {
        Box::pin(self.workflow_correct(g, c))
    }
    fn task_status(
        &self,
        g: AuthorizationGrant<ViewProjectOperationalStatus>,
        id: TaskId,
    ) -> BoxFuture<'_, Result<TaskStatus, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, s) = begin(self, g, false).await?;
            let value = task_view(&mut tx, s, id).await?;
            tx.commit().await.map_err(db)?;
            Ok(value)
        })
    }
}
impl PlatformWorkflowRepository for PostgresPersistence {
    fn task_status_as_admin(
        &self,
        a: PlatformAdminContext,
        r: AdministrativeReason,
        project: ProjectId,
        id: TaskId,
    ) -> BoxFuture<'_, Result<TaskStatus, WorkflowFailure>> {
        Box::pin(async move {
            let PlatformScope::Organization(org) = a.scope() else {
                return Err(TenancyFailure::Forbidden.into());
            };
            let mut tx = begin_platform(&self.pool, a).await.map_err(context_error)?;
            let s = Scope {
                org,
                project,
                actor: Some(a.administrator_id()),
                correlation: a.correlation_id(),
                generation: 0,
                basis: "admin",
            };
            let value = task_view(&mut tx, s, id).await?;
            sqlx::query("INSERT INTO linex.audit_events(id,actor_type,actor_user_id,effective_scope,organization_id,project_id,action,target_type,target_id,reason,correlation_id,occurred_at,after_state) VALUES($1,'authenticated_user',$2,'platform_organization',$3,$4,'workflow.read_as_admin','project',$4,$5,$6,clock_timestamp(),$7::jsonb)").bind(linex_domain::AuditEventId::generate().as_uuid()).bind(a.administrator_id().as_uuid()).bind(org.as_uuid()).bind(project.as_uuid()).bind(r.as_str()).bind(a.correlation_id().as_uuid()).bind(serde_json::json!({"record_id":id.to_string()}).to_string()).execute(&mut *tx).await.map_err(db)?;
            tx.commit().await.map_err(db)?;
            Ok(value)
        })
    }
}

async fn task_view(tx: &mut Tx<'_>, s: Scope, id: TaskId) -> Result<TaskStatus, WorkflowFailure> {
    let row=sqlx::query("SELECT id,project_id,lifecycle_state,scheduling_status,pause_reason,pause_until,revision,created_at FROM linex.tasks WHERE organization_id=$1 AND project_id=$2 AND id=$3").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(id.as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?.ok_or(TenancyFailure::NotFound)?;
    status(&row)
}
