//! Declarative integrity checks supplement the real repository races.
use super::*;
use sqlx::Executor;
async fn code(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, query: &'static str) -> String {
    tx.execute(query)
        .await
        .unwrap_err()
        .as_database_error()
        .unwrap()
        .code()
        .unwrap()
        .into_owned()
}
#[allow(
    clippy::too_many_lines,
    reason = "one runtime-role transaction fixture qualifies scoped references and unavailable future identities"
)]
pub(super) async fn run(f: &Fixture) {
    let h = ProjectSettingsRepository::current(f.first.as_ref(), f.config)
        .await
        .unwrap()
        .head
        .unwrap();
    terminal_identity(f, &h).await;
    let t = WorkflowRepository::create_task(
        f.first.as_ref(),
        f.grant,
        TaskSeed {
            settings_revision: h.id,
            settings_number: h.number,
            ..f.seed("constraint-task")
        },
    )
    .await
    .unwrap();
    let seed = ExecutionSeed {
        settings_revision: h.id,
        settings_number: h.number,
        retention_days: h.effective.retention_days,
        ..f.execution(t.id, t.revision)
    };
    let id = seed.id;
    WorkflowRepository::create_execution(f.first.as_ref(), f.grant, seed)
        .await
        .unwrap();
    let foreign = ProjectSettingsRepository::current(f.first.as_ref(), f.foreign_config)
        .await
        .unwrap()
        .head
        .unwrap();
    let mapping = foreign.mappings.unwrap();
    let other = WorkflowRepository::create_task(
        f.first.as_ref(),
        f.foreign,
        TaskSeed {
            id: TaskId::generate(),
            plane_connection: mapping.plane_connection_id,
            plane_discovery: mapping.plane_discovery_id,
            plane_workspace: mapping.plane_workspace.clone(),
            plane_project: mapping.plane_project_id.clone(),
            plane_work_item: "foreign-constraint-item".into(),
            settings_revision: foreign.id,
            settings_number: foreign.number,
        },
    )
    .await
    .unwrap();
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let error=sqlx::query("INSERT INTO linex.execution_snapshots(id,organization_id,project_id,task_id,settings_revision_id,created_at) VALUES($1,$2,$3,$4,$5,clock_timestamp())").bind(DomainEventId::generate().as_uuid()).bind(f.owner.organization_id().as_uuid()).bind(f.grant.scope().project_id().unwrap().as_uuid()).bind(other.id.as_uuid()).bind(h.id.as_uuid()).execute(&mut *tx).await.unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("23503")
    );
    tx.rollback().await.unwrap();
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let second = ExecutionId::generate();
    sqlx::query("INSERT INTO linex.executions(id,organization_id,project_id,task_id,attempt_number,attempt_type,origin,snapshot_id,settings_revision_id,settings_number,retention_days,requested_cli,created_at) SELECT $1,organization_id,project_id,task_id,attempt_number+100,'retry','manager',snapshot_id,settings_revision_id,settings_number,retention_days,requested_cli,clock_timestamp() FROM linex.executions WHERE id=$2").bind(second.as_uuid()).bind(id.as_uuid()).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.execution_events(id,organization_id,project_id,task_id,execution_id,revision,prior_revision,task_revision,kind,phase,fence,reason_code,correlation_id,recorded_at,origin) SELECT $1,organization_id,project_id,task_id,$2,1,0,task_revision,'created','pending',0,'constraint_fixture',$3,clock_timestamp(),'manager' FROM linex.execution_events WHERE execution_id=$4 AND revision=1").bind(DomainEventId::generate().as_uuid()).bind(second.as_uuid()).bind(CorrelationId::generate().as_uuid()).bind(id.as_uuid()).execute(&mut *tx).await.unwrap();
    let error=sqlx::query("INSERT INTO linex.execution_runtime(execution_id,organization_id,project_id,task_id,revision,phase,fence,updated_at) SELECT $1,organization_id,project_id,task_id,1,'pending',0,clock_timestamp() FROM linex.executions WHERE id=$2").bind(second.as_uuid()).bind(id.as_uuid()).execute(&mut *tx).await.unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().constraint(),
        Some("execution_runtime_one_nonterminal")
    );
    tx.rollback().await.unwrap();
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let error=sqlx::query("INSERT INTO linex.executions(id,organization_id,project_id,task_id,attempt_number,attempt_type,origin,snapshot_id,settings_revision_id,settings_number,retention_days,requested_cli,credential_version_id,created_at) SELECT $1,organization_id,project_id,task_id,attempt_number+200,'retry','manager',snapshot_id,settings_revision_id,settings_number,retention_days,requested_cli,$2,clock_timestamp() FROM linex.executions WHERE id=$3").bind(ExecutionId::generate().as_uuid()).bind(DomainEventId::generate().as_uuid()).bind(id.as_uuid()).execute(&mut *tx).await.unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("23503")
    );
    tx.rollback().await.unwrap();
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let snapshot = DomainEventId::generate();
    sqlx::query("INSERT INTO linex.execution_snapshots(id,organization_id,project_id,task_id,settings_revision_id,created_at) SELECT $1,organization_id,project_id,id,settings_revision_id,clock_timestamp() FROM linex.tasks WHERE id=$2").bind(snapshot.as_uuid()).bind(t.id.as_uuid()).execute(&mut *tx).await.unwrap();
    let error=sqlx::query("INSERT INTO linex.execution_snapshot_items(id,organization_id,project_id,task_id,snapshot_id,ordinal,kind,source_identity,content_sha256,content,artifact_id) SELECT $1,organization_id,project_id,id,$2,1,'plane_attachment','synthetic/attachment',$3,'unavailable',$4 FROM linex.tasks WHERE id=$5").bind(DomainEventId::generate().as_uuid()).bind(snapshot.as_uuid()).bind([0_u8;32].as_slice()).bind(DomainEventId::generate().as_uuid()).bind(t.id.as_uuid()).execute(&mut *tx).await.unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("23514")
    );
    tx.rollback().await.unwrap();
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    assert_eq!(code(&mut tx,"INSERT INTO linex.tasks(id,organization_id,project_id,plane_connection_id,plane_discovery_id,plane_workspace,plane_project_id,plane_work_item_id,settings_revision_id,settings_number,lifecycle_state,scheduling_status,revision,created_at,updated_at) SELECT 'a54496f6-df5a-4f4f-a5a8-907d1a1290a1'::uuid,organization_id,project_id,plane_connection_id,plane_discovery_id,plane_workspace,plane_project_id,'invalid-uuid-fixture',settings_revision_id,settings_number,'queued','not_applicable',1,clock_timestamp(),clock_timestamp() FROM linex.tasks LIMIT 1").await,"23514");
    tx.rollback().await.unwrap();
}

/// Statistical terminal fixtures qualify lifetime identity, not M4.3 transition policy.
async fn terminal_identity(f: &Fixture, h: &linex_application::project_settings::SettingsRevision) {
    for lifecycle in [
        TaskLifecycle::Completed,
        TaskLifecycle::Canceled,
        TaskLifecycle::Failed,
    ] {
        let seed = TaskSeed {
            settings_revision: h.id,
            settings_number: h.number,
            ..f.seed(&format!("terminal-identity-{}", lifecycle.as_str()))
        };
        let task = WorkflowRepository::create_task(f.first.as_ref(), f.grant, seed.clone())
            .await
            .unwrap();
        let mut c = migration_connection(&f.migration).await;
        let mut tx = c.begin().await.unwrap();
        tx.execute("ALTER TABLE linex.tasks DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_events DISABLE ROW LEVEL SECURITY").await.unwrap();
        sqlx::query("INSERT INTO linex.task_events(id,organization_id,project_id,task_id,revision,prior_state,lifecycle_state,scheduling_status,origin,actor_user_id,reason_code,correlation_id,recorded_at) SELECT $1,organization_id,project_id,id,revision+1,lifecycle_state,$2,'not_applicable','manager',$3,'terminal_identity_fixture',$4,clock_timestamp() FROM linex.tasks WHERE id=$5").bind(DomainEventId::generate().as_uuid()).bind(lifecycle.as_str()).bind(f.owner.user_id().as_uuid()).bind(CorrelationId::generate().as_uuid()).bind(task.id.as_uuid()).execute(&mut *tx).await.unwrap();
        sqlx::query("UPDATE linex.tasks SET lifecycle_state=$2,scheduling_status='not_applicable',pause_reason=NULL,pause_until=NULL,revision=revision+1,updated_at=clock_timestamp() WHERE id=$1").bind(task.id.as_uuid()).bind(lifecycle.as_str()).execute(&mut *tx).await.unwrap();
        tx.execute("SET CONSTRAINTS ALL IMMEDIATE; ALTER TABLE linex.tasks ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_events ENABLE ROW LEVEL SECURITY").await.unwrap();
        tx.commit().await.unwrap();
        let replay = WorkflowRepository::create_task(
            f.second.as_ref(),
            f.grant,
            TaskSeed {
                id: TaskId::generate(),
                ..seed
            },
        )
        .await
        .unwrap();
        assert_eq!(replay.id, task.id);
        assert_eq!(replay.lifecycle, lifecycle);
        assert_eq!(replay.scheduling.status, SchedulingStatus::NotApplicable);
    }
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let error = tx
        .execute(
            "INSERT INTO linex.execution_results SELECT * FROM linex.execution_results LIMIT 1",
        )
        .await
        .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("23505")
    );
    tx.rollback().await.unwrap();
}

pub(super) async fn deletion_fence(f: &Fixture) {
    let config = ProjectRepository::configuration(f.first.as_ref(), f.config)
        .await
        .unwrap();
    let project = config.project.id;
    let task: TaskId = "019f0000-0000-7000-8000-000000005000".parse().unwrap();
    let execution: ExecutionId = "019f0001-0000-7000-8000-000000005000".parse().unwrap();
    ProjectRepository::delete(
        f.first.as_ref(),
        f.owner,
        project,
        TransitionProjectCommand {
            expected: config.project.revision,
            transition: ProjectTransition::Delete,
            typed_name: Some(config.project.name.as_str().into()),
        },
    )
    .await
    .unwrap();
    assert!(
        WorkflowRepository::task_status(f.second.as_ref(), f.view, task)
            .await
            .is_err()
    );
    assert!(
        WorkflowRepository::reconstruct_execution(f.second.as_ref(), f.source, task, execution)
            .await
            .is_err()
    );
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let counts:(i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM linex.tasks WHERE organization_id=$1 AND project_id=$2),(SELECT count(*) FROM linex.task_events WHERE organization_id=$1 AND project_id=$2),(SELECT count(*) FROM linex.execution_snapshots WHERE organization_id=$1 AND project_id=$2),(SELECT count(*) FROM linex.execution_results WHERE organization_id=$1 AND project_id=$2)").bind(f.owner.organization_id().as_uuid()).bind(project.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(counts, (0, 0, 0, 0));
    tx.commit().await.unwrap();
}
