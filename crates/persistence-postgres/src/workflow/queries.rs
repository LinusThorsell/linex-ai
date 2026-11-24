use linex_application::{
    AuthorizationGrant, BoxFuture, Capability, OrganizationMemberContext, PlatformAdminContext,
    PlatformScope, TenancyFailure, ViewProjectOperationalStatus, ViewProjectSourceContent,
    workflow::{
        WorkflowFailure,
        outbox::DeliveryDisposition,
        queries::{
            DeveloperTask, DeveloperTaskEvent, ExecutionSummary, Page, PlatformTaskQueries,
            TaskBrowserSession, TaskPageQuery, TaskQueries, TaskSnapshot, TaskSyncHealth,
            TicketPriority, TimelineQuery, ViewerTask, ViewerTaskEvent,
        },
    },
};
use linex_domain::{
    AdministrativeReason, AuditEventId, DomainEventId, ExecutionId, OrganizationId, ProjectId,
    Revision, SettingsRevisionId, TaskId, UserId,
    workflow::{
        AttemptType, ExecutionPhase, PauseReason, SchedulingStatus, TaskLifecycle, TaskScheduling,
        WorkflowOrigin,
    },
};
use sqlx::{Postgres, QueryBuilder, Row, postgres::PgRow};

use super::{
    PostgresPersistence, Scope, Tx, begin, context_error, db, internal, optional_timestamp, status,
    timestamp,
};

const TASK_COLUMNS: &str = "t.id,t.project_id,t.lifecycle_state,t.scheduling_status,t.pause_reason,
    t.pause_until,t.revision,t.created_at,t.updated_at,t.plane_work_item_id,t.work_item_title,
    t.work_item_priority,h.disposition,h.last_code";
const TASK_SOURCE: &str = " FROM linex.tasks t
    LEFT JOIN LATERAL (
        SELECT s.disposition,s.last_code FROM linex.task_sync_health s
        WHERE (s.organization_id,s.project_id,s.task_id)=(t.organization_id,t.project_id,t.id)
          AND t.lifecycle_state='completed' AND s.task_revision<=t.revision
        ORDER BY s.task_revision DESC LIMIT 1
    ) h ON true";

const EVENT_COLUMNS: &str =
    "id,revision,prior_state,lifecycle_state,scheduling_status,pause_reason,
    pause_until,origin,reason_code,recorded_at";

impl TaskQueries for PostgresPersistence {
    fn resolve_task(
        &self,
        member: OrganizationMemberContext,
        task: TaskId,
    ) -> BoxFuture<'_, Result<ProjectId, WorkflowFailure>> {
        Box::pin(async move {
            let mut tx = member_transaction(self, member).await?;
            let project = resolve(&mut tx, member.organization_id(), task).await?;
            tx.commit().await.map_err(db)?;
            Ok(project)
        })
    }

    fn list_tasks(
        &self,
        member: OrganizationMemberContext,
        query: TaskPageQuery,
    ) -> BoxFuture<'_, Result<Page<ViewerTask>, WorkflowFailure>> {
        Box::pin(async move {
            let mut tx = member_transaction(self, member).await?;
            let org = member.organization_id();
            let assignments = (member.role() == linex_domain::OrganizationRole::Member)
                .then_some(member.membership_id());
            if let Some(project) = query.project {
                available_project(&mut tx, org, project).await?;
            }
            let page = list(&mut tx, org, &query, assignments).await?;
            tx.commit().await.map_err(db)?;
            Ok(page)
        })
    }

    fn viewer_task(
        &self,
        grant: AuthorizationGrant<ViewProjectOperationalStatus>,
        task: TaskId,
    ) -> BoxFuture<'_, Result<TaskSnapshot<ViewerTask>, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, scope) = begin(self, grant, false).await?;
            let row = task_row(&mut tx, scope.org, scope.project, task, false).await?;
            let task = viewer(&row)?;
            tx.commit().await.map_err(db)?;
            Ok(TaskSnapshot {
                task,
                authorization_generation: scope.generation,
            })
        })
    }

    fn developer_task(
        &self,
        grant: AuthorizationGrant<ViewProjectSourceContent>,
        task: TaskId,
    ) -> BoxFuture<'_, Result<TaskSnapshot<DeveloperTask>, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, scope) = begin(self, grant, true).await?;
            let task = developer(&mut tx, scope, task).await?;
            tx.commit().await.map_err(db)?;
            Ok(TaskSnapshot {
                task,
                authorization_generation: scope.generation,
            })
        })
    }

    fn developer_stream_snapshot(
        &self,
        grant: AuthorizationGrant<ViewProjectSourceContent>,
        task: TaskId,
        session: TaskBrowserSession,
    ) -> BoxFuture<'_, Result<TaskSnapshot<ViewerTask>, WorkflowFailure>> {
        Box::pin(stream_snapshot(self, grant, task, session, true))
    }

    fn viewer_stream_snapshot(
        &self,
        grant: AuthorizationGrant<ViewProjectOperationalStatus>,
        task: TaskId,
        session: TaskBrowserSession,
    ) -> BoxFuture<'_, Result<TaskSnapshot<ViewerTask>, WorkflowFailure>> {
        Box::pin(stream_snapshot(self, grant, task, session, false))
    }

    fn viewer_timeline(
        &self,
        grant: AuthorizationGrant<ViewProjectOperationalStatus>,
        task: TaskId,
        query: TimelineQuery,
    ) -> BoxFuture<'_, Result<Page<ViewerTaskEvent>, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, scope) = begin(self, grant, false).await?;
            let rows = events(&mut tx, scope.org, scope.project, task, query, false).await?;
            let result = page(rows, usize::from(query.size.get()), event)?;
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }

    fn developer_timeline(
        &self,
        grant: AuthorizationGrant<ViewProjectSourceContent>,
        task: TaskId,
        query: TimelineQuery,
    ) -> BoxFuture<'_, Result<Page<DeveloperTaskEvent>, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, scope) = begin(self, grant, true).await?;
            let result = developer_events(&mut tx, scope.org, scope.project, task, query).await?;
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }
}

impl PlatformTaskQueries for PostgresPersistence {
    fn stream_snapshot_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        task: TaskId,
        session: TaskBrowserSession,
    ) -> BoxFuture<'_, Result<TaskSnapshot<ViewerTask>, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, org, generation) = admin_transaction(self, admin).await?;
            let project = resolve(&mut tx, org, task).await?;
            let row = task_row(&mut tx, org, project, task, false).await?;
            let projection = viewer(&row)?;
            audit_read(
                &mut tx,
                admin,
                reason,
                org,
                Some(project),
                Some(task),
                AdminTaskRead::Stream,
            )
            .await?;
            require_stream_session(&mut tx, admin.administrator_id(), session).await?;
            tx.commit().await.map_err(db)?;
            Ok(TaskSnapshot {
                task: projection,
                authorization_generation: generation,
            })
        })
    }
    fn list_tasks_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        query: TaskPageQuery,
    ) -> BoxFuture<'_, Result<Page<ViewerTask>, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, org, _) = admin_transaction(self, admin).await?;
            if let Some(project) = query.project {
                available_project(&mut tx, org, project).await?;
            }
            let result = list(&mut tx, org, &query, None).await?;
            audit_read(
                &mut tx,
                admin,
                reason,
                org,
                query.project,
                None,
                AdminTaskRead::List,
            )
            .await?;
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }

    fn task_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        task: TaskId,
    ) -> BoxFuture<'_, Result<TaskSnapshot<DeveloperTask>, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, org, generation) = admin_transaction(self, admin).await?;
            let project = resolve(&mut tx, org, task).await?;
            let scope = Scope {
                org,
                project,
                generation,
                actor: Some(admin.administrator_id()),
                correlation: admin.correlation_id(),
                basis: "platform_admin",
            };
            let detail = developer(&mut tx, scope, task).await?;
            audit_read(
                &mut tx,
                admin,
                reason,
                org,
                Some(project),
                Some(task),
                AdminTaskRead::Detail,
            )
            .await?;
            tx.commit().await.map_err(db)?;
            Ok(TaskSnapshot {
                task: detail,
                authorization_generation: generation,
            })
        })
    }

    fn timeline_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        task: TaskId,
        query: TimelineQuery,
    ) -> BoxFuture<'_, Result<Page<DeveloperTaskEvent>, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, org, _) = admin_transaction(self, admin).await?;
            let project = resolve(&mut tx, org, task).await?;
            let result = developer_events(&mut tx, org, project, task, query).await?;
            audit_read(
                &mut tx,
                admin,
                reason,
                org,
                Some(project),
                Some(task),
                AdminTaskRead::Timeline,
            )
            .await?;
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }
}

async fn stream_snapshot<C: Capability>(
    repository: &PostgresPersistence,
    grant: AuthorizationGrant<C>,
    task: TaskId,
    session: TaskBrowserSession,
    source: bool,
) -> Result<TaskSnapshot<ViewerTask>, WorkflowFailure> {
    let user = grant.actor_user_id();
    let (mut tx, scope) = begin(repository, grant, source).await?;
    let row = task_row(&mut tx, scope.org, scope.project, task, false).await?;
    let projection = viewer(&row)?;
    require_stream_session(&mut tx, user, session).await?;
    tx.commit().await.map_err(db)?;
    Ok(TaskSnapshot {
        task: projection,
        authorization_generation: scope.generation,
    })
}

pub(super) async fn require_stream_session(
    tx: &mut Tx<'_>,
    actor: UserId,
    session: TaskBrowserSession,
) -> Result<(), WorkflowFailure> {
    crate::context::enter_session_check(tx)
        .await
        .map_err(context_error)?;
    let (inactivity, absolute): (time::OffsetDateTime, time::OffsetDateTime) = sqlx::query_as(
        "SELECT inactivity_expires_at,absolute_expires_at FROM linex.sessions
         WHERE id=$1 AND user_id=$2 AND verifier_hash=$3 AND revoked_at IS NULL FOR SHARE",
    )
    .bind(session.id.as_uuid())
    .bind(actor.as_uuid())
    .bind(session.verifier.expose().as_slice())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(WorkflowFailure::SessionInvalid)?;
    let now = super::now(tx).await?.as_offset_datetime();
    if now >= inactivity || now >= absolute {
        return Err(WorkflowFailure::SessionInvalid);
    }
    Ok(())
}

async fn member_transaction(
    repository: &PostgresPersistence,
    member: OrganizationMemberContext,
) -> Result<Tx<'_>, WorkflowFailure> {
    let mut tx = crate::context::begin_member(&repository.pool, member)
        .await
        .map_err(context_error)?;
    crate::tenancy::require_member(&mut tx, member).await?;
    Ok(tx)
}

pub(super) async fn admin_transaction(
    repository: &PostgresPersistence,
    admin: PlatformAdminContext,
) -> Result<(Tx<'_>, OrganizationId, i64), WorkflowFailure> {
    let PlatformScope::Organization(org) = admin.scope() else {
        return Err(TenancyFailure::Forbidden.into());
    };
    let mut tx = crate::context::begin_platform(&repository.pool, admin)
        .await
        .map_err(context_error)?;
    let (state, generation): (String, i64) = sqlx::query_as(
        "SELECT lifecycle_state,authorization_generation FROM linex.organizations
         WHERE id=$1 FOR SHARE",
    )
    .bind(org.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(TenancyFailure::NotFound)?;
    if state != "active" {
        return Err(TenancyFailure::OrganizationSuspended.into());
    }
    Ok((tx, org, generation))
}

pub(super) enum AdminTaskRead {
    List,
    Detail,
    Timeline,
    Stream,
    Operation(DomainEventId),
}

impl AdminTaskRead {
    fn details(self, task: Option<TaskId>) -> serde_json::Value {
        let collection = match self {
            Self::List => "list",
            Self::Detail => "detail",
            Self::Timeline => "timeline",
            Self::Stream => "stream",
            Self::Operation(operation) => {
                return serde_json::json!({"collection": "operation", "record_id": task, "operation_id": operation});
            }
        };
        serde_json::json!({"collection": collection, "record_id": task})
    }
}

pub(super) async fn audit_read(
    tx: &mut Tx<'_>,
    admin: PlatformAdminContext,
    reason: AdministrativeReason,
    org: OrganizationId,
    project: Option<ProjectId>,
    task: Option<TaskId>,
    read: AdminTaskRead,
) -> Result<(), WorkflowFailure> {
    let details = read.details(task);
    if let Some(project) = project {
        sqlx::query(
            "INSERT INTO linex.audit_events(id,actor_type,actor_user_id,effective_scope,
             organization_id,project_id,action,target_type,target_id,reason,correlation_id,
             occurred_at,after_state)
             VALUES($1,'authenticated_user',$2,'platform_organization',$3,$4,
             'workflow.read_as_admin','project',$4,$5,$6,clock_timestamp(),$7::jsonb)",
        )
        .bind(AuditEventId::generate().as_uuid())
        .bind(admin.administrator_id().as_uuid())
        .bind(org.as_uuid())
        .bind(project.as_uuid())
        .bind(reason.as_str())
        .bind(admin.correlation_id().as_uuid())
        .bind(details.to_string())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    } else {
        crate::tenancy::append_audit(
            tx,
            admin.administrator_id(),
            "platform_organization",
            Some(org),
            "workflow.list_as_admin",
            "organization",
            Some(org.as_uuid()),
            None,
            Some(details),
            Some(&reason),
            admin.correlation_id(),
        )
        .await?;
    }
    Ok(())
}

async fn available_project(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    project: ProjectId,
) -> Result<(), WorkflowFailure> {
    sqlx::query_scalar::<_, bool>(
        "SELECT true FROM linex.projects WHERE organization_id=$1 AND id=$2 AND ordinary_access",
    )
    .bind(org.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(TenancyFailure::NotFound)?;
    Ok(())
}

pub(super) async fn resolve(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    task: TaskId,
) -> Result<ProjectId, WorkflowFailure> {
    let id = sqlx::query_scalar::<_, uuid::Uuid>(
        "SELECT project_id FROM linex.tasks WHERE organization_id=$1 AND id=$2",
    )
    .bind(org.as_uuid())
    .bind(task.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(TenancyFailure::NotFound)?;
    ProjectId::from_uuid(id).map_err(internal)
}

async fn list(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    filters: &TaskPageQuery,
    assignment_member: Option<linex_domain::MembershipId>,
) -> Result<Page<ViewerTask>, WorkflowFailure> {
    let mut query = QueryBuilder::<Postgres>::new("SELECT ");
    build_list(&mut query, org, filters, assignment_member);
    page(
        query.build().fetch_all(&mut **tx).await.map_err(db)?,
        usize::from(filters.size.get()),
        viewer,
    )
}

fn build_list(
    query: &mut QueryBuilder<Postgres>,
    org: OrganizationId,
    filters: &TaskPageQuery,
    assignment_member: Option<linex_domain::MembershipId>,
) {
    query
        .push(TASK_COLUMNS)
        .push(TASK_SOURCE)
        .push(" WHERE t.organization_id=");
    query.push_bind(org.as_uuid());
    if let Some(member) = assignment_member {
        query.push(
            " AND EXISTS (SELECT 1 FROM linex.project_role_assignments a
                 WHERE a.organization_id=t.organization_id AND a.project_id=t.project_id
                 AND a.organization_membership_id=",
        );
        query.push_bind(member.as_uuid());
        if filters.author.is_some() {
            query.push(" AND a.role IN ('developer','operator')");
        }
        query.push(")");
    }
    if let Some(project) = filters.project {
        query
            .push(" AND t.project_id=")
            .push_bind(project.as_uuid());
    }
    if let Some(lifecycle) = filters.lifecycle {
        query
            .push(" AND t.lifecycle_state=")
            .push_bind(lifecycle.as_str());
    }
    if let Some(author) = filters.author.as_ref() {
        query
            .push(" AND t.work_item_author=")
            .push_bind(author.clone());
    }
    if let Some(search) = filters.search.as_ref() {
        query.push(" AND (strpos(lower(t.work_item_title),");
        query
            .push_bind(search.clone())
            .push(")>0 OR strpos(lower(t.plane_work_item_id),");
        query.push_bind(search.clone()).push(")>0)");
    }
    if let Some(after) = filters.after {
        query.push(" AND (t.work_item_priority_band,t.created_at,t.id)>(");
        query.push_bind(after.priority_band).push(",");
        query
            .push_bind(after.created_at.as_offset_datetime())
            .push(",");
        query.push_bind(after.id.as_uuid()).push(")");
    }
    query.push(" ORDER BY t.work_item_priority_band,t.created_at,t.id LIMIT ");
    query.push_bind(i64::from(filters.size.get()) + 1);
}

#[cfg(test)]
pub(crate) async fn explain_list(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    filters: &TaskPageQuery,
) -> Result<Vec<String>, WorkflowFailure> {
    let mut query = QueryBuilder::<Postgres>::new("EXPLAIN (FORMAT TEXT) SELECT ");
    build_list(&mut query, org, filters, None);
    query
        .build_query_scalar()
        .fetch_all(&mut **tx)
        .await
        .map_err(db)
}

async fn task_row(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    project: ProjectId,
    id: TaskId,
    source: bool,
) -> Result<PgRow, WorkflowFailure> {
    let extra = if source {
        ",t.settings_revision_id,t.work_item_author"
    } else {
        ""
    };
    let mut sql = QueryBuilder::<Postgres>::new("SELECT ");
    sql.push(TASK_COLUMNS)
        .push(extra)
        .push(TASK_SOURCE)
        .push(" WHERE t.organization_id=$1 AND t.project_id=$2 AND t.id=$3");
    sql.build()
        .bind(org.as_uuid())
        .bind(project.as_uuid())
        .bind(id.as_uuid())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .ok_or_else(|| TenancyFailure::NotFound.into())
}

fn viewer(row: &PgRow) -> Result<ViewerTask, WorkflowFailure> {
    let sync = row
        .try_get::<Option<&str>, _>("disposition")
        .map_err(internal)?
        .map(|value| {
            let disposition = DeliveryDisposition::parse(value).ok_or_else(|| internal(()))?;
            Ok::<_, WorkflowFailure>(TaskSyncHealth {
                status: disposition.sync_health(),
                disposition,
                diagnostic_code: row.try_get("last_code").map_err(internal)?,
            })
        })
        .transpose()?;
    Ok(ViewerTask {
        status: status(row)?,
        work_item_id: row.try_get("plane_work_item_id").map_err(internal)?,
        title: row.try_get("work_item_title").map_err(internal)?,
        priority: row
            .try_get::<Option<i16>, _>("work_item_priority")
            .map_err(internal)?
            .and_then(TicketPriority::from_rank),
        updated_at: timestamp(row, "updated_at")?,
        sync,
    })
}

async fn developer(
    tx: &mut Tx<'_>,
    scope: Scope,
    task: TaskId,
) -> Result<DeveloperTask, WorkflowFailure> {
    let Scope { org, project, .. } = scope;
    let row = task_row(tx, org, project, task, true).await?;
    let executions = sqlx::query(
        "SELECT e.id,e.attempt_number,e.attempt_type,e.settings_revision_id,e.created_at,
                r.phase,r.started_at,r.ended_at
         FROM linex.executions e JOIN linex.execution_runtime r
          ON (e.organization_id,e.project_id,e.task_id,e.id)=
             (r.organization_id,r.project_id,r.task_id,r.execution_id)
         WHERE e.organization_id=$1 AND e.project_id=$2 AND e.task_id=$3
         ORDER BY e.attempt_number DESC LIMIT 26",
    )
    .bind(org.as_uuid())
    .bind(project.as_uuid())
    .bind(task.as_uuid())
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let executions = page(executions, 25, |row| {
        Ok(ExecutionSummary {
            id: ExecutionId::from_uuid(row.try_get("id").map_err(internal)?).map_err(internal)?,
            attempt_number: row.try_get("attempt_number").map_err(internal)?,
            attempt_type: AttemptType::parse(row.try_get("attempt_type").map_err(internal)?)?,
            phase: ExecutionPhase::parse(row.try_get("phase").map_err(internal)?)?,
            settings_revision: SettingsRevisionId::from_uuid(
                row.try_get("settings_revision_id").map_err(internal)?,
            )
            .map_err(internal)?,
            created_at: timestamp(row, "created_at")?,
            started_at: optional_timestamp(row, "started_at")?,
            ended_at: optional_timestamp(row, "ended_at")?,
        })
    })?;
    let operational = viewer(&row)?;
    let (allowed_actions, merge_head) =
        super::transitions::available_actions(tx, scope, operational.status).await?;
    Ok(DeveloperTask {
        operational,
        author: row.try_get("work_item_author").map_err(internal)?,
        settings_revision: SettingsRevisionId::from_uuid(
            row.try_get("settings_revision_id").map_err(internal)?,
        )
        .map_err(internal)?,
        executions: executions.items,
        older_executions: executions.has_more,
        allowed_actions,
        merge_head,
    })
}

async fn events(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    project: ProjectId,
    task: TaskId,
    query: TimelineQuery,
    source: bool,
) -> Result<Vec<PgRow>, WorkflowFailure> {
    task_row(tx, org, project, task, false).await?;
    let extra = if source {
        ",actor_user_id,command_id"
    } else {
        ""
    };
    let mut sql = QueryBuilder::<Postgres>::new("SELECT ");
    sql.push(EVENT_COLUMNS).push(extra).push(
        " FROM linex.task_events
         WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND revision>$4
         ORDER BY revision ASC LIMIT $5",
    );
    sql.build()
        .bind(org.as_uuid())
        .bind(project.as_uuid())
        .bind(task.as_uuid())
        .bind(query.after.map_or(0, Revision::get))
        .bind(i64::from(query.size.get()) + 1)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)
}

async fn developer_events(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    project: ProjectId,
    task: TaskId,
    query: TimelineQuery,
) -> Result<Page<DeveloperTaskEvent>, WorkflowFailure> {
    let rows = events(tx, org, project, task, query, true).await?;
    page(rows, usize::from(query.size.get()), |row| {
        Ok(DeveloperTaskEvent {
            operational: event(row)?,
            actor: row
                .try_get::<Option<uuid::Uuid>, _>("actor_user_id")
                .map_err(internal)?
                .map(UserId::from_uuid)
                .transpose()
                .map_err(internal)?,
            command: row
                .try_get::<Option<uuid::Uuid>, _>("command_id")
                .map_err(internal)?
                .map(DomainEventId::from_uuid)
                .transpose()
                .map_err(internal)?,
        })
    })
}

fn event(row: &PgRow) -> Result<ViewerTaskEvent, WorkflowFailure> {
    let lifecycle = TaskLifecycle::parse(row.try_get("lifecycle_state").map_err(internal)?)?;
    Ok(ViewerTaskEvent {
        id: DomainEventId::from_uuid(row.try_get("id").map_err(internal)?).map_err(internal)?,
        revision: Revision::new(row.try_get("revision").map_err(internal)?).map_err(internal)?,
        before: row
            .try_get::<Option<&str>, _>("prior_state")
            .map_err(internal)?
            .map(TaskLifecycle::parse)
            .transpose()?,
        lifecycle,
        scheduling: TaskScheduling {
            status: SchedulingStatus::parse(row.try_get("scheduling_status").map_err(internal)?)?,
            reason: row
                .try_get::<Option<&str>, _>("pause_reason")
                .map_err(internal)?
                .map(PauseReason::parse)
                .transpose()?,
            until: optional_timestamp(row, "pause_until")?,
        }
        .validate(lifecycle)?,
        origin: WorkflowOrigin::parse(row.try_get("origin").map_err(internal)?)?,
        reason: linex_application::workflow::queries::public_task_reason(
            row.try_get("reason_code").map_err(internal)?,
        ),
        recorded_at: timestamp(row, "recorded_at")?,
    })
}

fn page<T>(
    rows: Vec<PgRow>,
    size: usize,
    decode: impl Fn(&PgRow) -> Result<T, WorkflowFailure>,
) -> Result<Page<T>, WorkflowFailure> {
    let has_more = rows.len() > size;
    let items = rows
        .into_iter()
        .take(size)
        .map(|row| decode(&row))
        .collect::<Result<_, _>>()?;
    Ok(Page { items, has_more })
}
