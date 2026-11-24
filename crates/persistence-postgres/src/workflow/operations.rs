use linex_application::{
    AuthorizationGrant, BoxFuture, PlatformAdminContext, TenancyFailure, ViewProjectSourceContent,
    workflow::{
        WorkflowFailure,
        operations::{
            CommandProgress, PlatformTaskOperationQueries, TaskOperation, TaskOperationQueries,
        },
    },
};
use linex_domain::{
    AdministrativeReason, DomainEventId, Revision, TaskId, workflow::TaskCommandKind,
};
use sqlx::Row;

use super::{PostgresPersistence, Scope, Tx, begin, db, internal, optional_timestamp, timestamp};

impl TaskOperationQueries for PostgresPersistence {
    fn task_operation(
        &self,
        grant: AuthorizationGrant<ViewProjectSourceContent>,
        task: TaskId,
        operation: DomainEventId,
    ) -> BoxFuture<'_, Result<TaskOperation, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, scope) = begin(self, grant, true).await?;
            let result = read(&mut tx, scope, task, operation).await?;
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }
}

impl PlatformTaskOperationQueries for PostgresPersistence {
    fn task_operation_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        task: TaskId,
        operation: DomainEventId,
    ) -> BoxFuture<'_, Result<TaskOperation, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, org, generation) = super::queries::admin_transaction(self, admin).await?;
            let project = super::queries::resolve(&mut tx, org, task).await?;
            let scope = Scope {
                org,
                project,
                generation,
                actor: Some(admin.administrator_id()),
                correlation: admin.correlation_id(),
                basis: "platform_admin",
            };
            let result = read(&mut tx, scope, task, operation).await?;
            super::queries::audit_read(
                &mut tx,
                admin,
                reason,
                org,
                Some(project),
                Some(task),
                super::queries::AdminTaskRead::Operation(operation),
            )
            .await?;
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }
}

async fn read(
    tx: &mut Tx<'_>,
    scope: Scope,
    task: TaskId,
    operation: DomainEventId,
) -> Result<TaskOperation, WorkflowFailure> {
    let row = sqlx::query(
        "SELECT c.kind,e.revision,c.accepted_at,e.recorded_at,e.reason_code,i.id AS job
         FROM linex.task_commands c
         JOIN LATERAL (
             SELECT revision,recorded_at,reason_code FROM linex.task_events
             WHERE organization_id=c.organization_id AND project_id=c.project_id
               AND task_id=c.task_id AND command_id=c.id AND reason_code<>'command_recorded'
             ORDER BY revision LIMIT 1
         ) e ON true
         LEFT JOIN linex.task_transition_intents i
           ON (i.organization_id,i.project_id,i.task_id,i.task_revision)=
              (c.organization_id,c.project_id,c.task_id,e.revision)
           AND i.kind=CASE WHEN c.kind='cancel' THEN 'cleanup_worker'
                        WHEN c.kind='merge' THEN 'verify_merge' ELSE 'prepare_attempt' END
         WHERE c.organization_id=$1 AND c.project_id=$2 AND c.task_id=$3 AND c.id=$4
           AND c.origin='ui'",
    )
    .bind(scope.org.as_uuid())
    .bind(scope.project.as_uuid())
    .bind(task.as_uuid())
    .bind(operation.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(TenancyFailure::NotFound)?;
    let revision = Revision::new(row.try_get("revision").map_err(internal)?).map_err(internal)?;
    let (progress, settled_at) = if let Some(job) = row
        .try_get::<Option<uuid::Uuid>, _>("job")
        .map_err(internal)?
    {
        sqlx::query("SELECT pg_catalog.set_config('linex.task_job_enqueue',$1,true)")
            .bind(job.to_string())
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        let job = sqlx::query(
            "SELECT disposition,finished_at FROM linex.task_jobs
             WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND task_revision=$4 AND id=$5",
        ).bind(scope.org.as_uuid()).bind(scope.project.as_uuid()).bind(task.as_uuid())
        .bind(revision.get()).bind(job).fetch_one(&mut **tx).await.map_err(db)?;
        let progress = match job
            .try_get::<Option<&str>, _>("disposition")
            .map_err(internal)?
        {
            None => CommandProgress::Pending,
            Some("completed") => CommandProgress::Applied,
            Some("stale") => CommandProgress::Superseded,
            Some("dead_letter") => CommandProgress::Failed,
            _ => return Err(internal(())),
        };
        (progress, optional_timestamp(&job, "finished_at")?)
    } else {
        let progress =
            if row.try_get::<&str, _>("reason_code").map_err(internal)? == "invariant_violation" {
                CommandProgress::Failed
            } else {
                CommandProgress::Applied
            };
        (progress, Some(timestamp(&row, "recorded_at")?))
    };
    Ok(TaskOperation {
        id: operation,
        task,
        kind: TaskCommandKind::parse(row.try_get("kind").map_err(internal)?)?,
        accepted_revision: revision,
        progress,
        accepted_at: timestamp(&row, "accepted_at")?,
        settled_at,
    })
}
