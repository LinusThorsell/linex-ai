//! Analyzed initial-scale statistical fixture; all plan reads use the runtime role.
use super::*;
use sqlx::Executor;
#[allow(
    clippy::too_many_lines,
    reason = "one analyzed scale fixture supports related task and intent plans"
)]
pub(super) async fn run(f: &Fixture) {
    let project = f.grant.scope().project_id().unwrap();
    let h = ProjectSettingsRepository::current(f.first.as_ref(), f.config)
        .await
        .unwrap()
        .head
        .unwrap();
    let mut c = migration_connection(&f.migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.provider_delivery_identities DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.tasks DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_events DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_deliveries DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_commands DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.execution_snapshots DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.execution_snapshot_items DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.executions DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.execution_events DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.execution_runtime DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.execution_results DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_transition_intents DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_git_observations DISABLE ROW LEVEL SECURITY;").await.unwrap();
    sqlx::query("INSERT INTO linex.tasks(id,organization_id,project_id,plane_connection_id,plane_discovery_id,plane_workspace,plane_project_id,plane_work_item_id,settings_revision_id,settings_number,lifecycle_state,scheduling_status,revision,created_at,updated_at) SELECT ('019f0000-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,$1,$2,$3,$4,$5,$6,'scale-item-'||n,$7,$8,CASE WHEN n<=20 THEN 'awaiting_review' WHEN n%3=0 THEN 'completed' WHEN n%3=1 THEN 'canceled' ELSE 'failed' END,'not_applicable',1,transaction_timestamp(),transaction_timestamp() FROM generate_series(1,10000) n")
        .bind(f.owner.organization_id().as_uuid()).bind(project.as_uuid()).bind(f.mappings.plane_connection_id.as_uuid()).bind(f.mappings.plane_discovery_id.as_uuid()).bind(&f.mappings.plane_workspace).bind(&f.mappings.plane_project_id).bind(h.id.as_uuid()).bind(h.number.get()).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.task_events(id,organization_id,project_id,task_id,revision,prior_state,lifecycle_state,scheduling_status,origin,actor_user_id,reason_code,correlation_id,recorded_at) SELECT ('019f0003-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,t.organization_id,t.project_id,t.id,1,NULL,t.lifecycle_state,t.scheduling_status,'manager',$1,'scale_fixture',$2,transaction_timestamp() FROM generate_series(1,10000) n JOIN linex.tasks t ON t.id=('019f0000-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid").bind(f.user.user_id().as_uuid()).bind(CorrelationId::generate().as_uuid()).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.execution_snapshots(id,organization_id,project_id,task_id,settings_revision_id,created_at) SELECT ('019f0002-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,organization_id,project_id,id,settings_revision_id,transaction_timestamp() FROM generate_series(1,10000) n JOIN linex.tasks t ON t.id=('019f0000-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid").execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.execution_snapshot_items(id,organization_id,project_id,task_id,snapshot_id,ordinal,kind,source_identity,source_version,content_sha256,content) SELECT ('019f0008-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,s.organization_id,s.project_id,s.task_id,s.id,1,'plane_title','scale-input-'||n,'1',sha256(convert_to('Synthetic scale input','UTF8')),'Synthetic scale input' FROM generate_series(1,10000) n JOIN linex.execution_snapshots s ON s.id=('019f0002-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid").execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.executions(id,organization_id,project_id,task_id,attempt_number,attempt_type,origin,snapshot_id,settings_revision_id,settings_number,retention_days,requested_cli,created_at) SELECT ('019f0001-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,t.organization_id,t.project_id,t.id,1,'readiness','manager',('019f0002-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,t.settings_revision_id,t.settings_number,$1,'synthetic-cli',transaction_timestamp() FROM generate_series(1,10000) n JOIN linex.tasks t ON t.id=('019f0000-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid").bind(i32::from(h.effective.retention_days)).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.execution_events(id,organization_id,project_id,task_id,execution_id,revision,prior_revision,task_revision,kind,phase,fence,ended_at,reason_code,correlation_id,recorded_at,origin) SELECT (CASE WHEN r=1 THEN '019f0004' ELSE '019f0005' END||'-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,e.organization_id,e.project_id,e.task_id,e.id,r,r-1,1,CASE WHEN r=1 THEN 'created' ELSE 'terminal' END,CASE WHEN r=1 THEN 'pending' ELSE 'succeeded' END,r-1,CASE WHEN r=2 THEN transaction_timestamp() ELSE NULL END,'scale_fixture',$1,transaction_timestamp(),'manager' FROM generate_series(1,10000) n CROSS JOIN generate_series(1,2) r JOIN linex.executions e ON e.id=('019f0001-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid").bind(CorrelationId::generate().as_uuid()).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.execution_results(execution_id,organization_id,project_id,task_id,event_id,outcome,reason_code,ended_at,sealed_summary,retention_deadline) SELECT e.id,e.organization_id,e.project_id,e.task_id,('019f0005-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,'succeeded','scale_fixture',transaction_timestamp(),'Synthetic retained result',transaction_timestamp()+($1::integer*interval '1 day') FROM generate_series(1,10000) n JOIN linex.executions e ON e.id=('019f0001-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid").bind(i32::from(h.effective.retention_days)).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.execution_runtime(execution_id,organization_id,project_id,task_id,revision,phase,fence,ended_at,updated_at) SELECT e.id,e.organization_id,e.project_id,e.task_id,2,'succeeded',1,transaction_timestamp(),transaction_timestamp() FROM generate_series(1,10000) n JOIN linex.executions e ON e.id=('019f0001-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid").execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.provider_delivery_identities(organization_id,provider,plane_connection_id,provider_delivery_id,event_kind,provider_api_version,source_version,body_sha256,received_at) SELECT t.organization_id,'plane',t.plane_connection_id,'scale-delivery-'||n,'workitem.updated','','1',sha256(convert_to('synthetic digest input','UTF8')),transaction_timestamp() FROM generate_series(1,10000) n JOIN linex.tasks t ON t.id=('019f0000-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid").execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.task_deliveries(id,organization_id,project_id,provider,plane_connection_id,provider_delivery_id,event_kind,source_version,body_sha256,received_at) SELECT ('019f0006-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,t.organization_id,t.project_id,'plane',t.plane_connection_id,'scale-delivery-'||n,'workitem.updated','1',sha256(convert_to('synthetic digest input','UTF8')),transaction_timestamp() FROM generate_series(1,10000) n JOIN linex.tasks t ON t.id=('019f0000-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid").execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.task_commands(id,organization_id,project_id,task_id,origin,kind,source_id,source_version,source_connection_id,delivery_id,actor_user_id,authorization_generation,authorization_basis,expected_task_revision,request_fingerprint,accepted_at) SELECT ('019f0007-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,t.organization_id,t.project_id,t.id,'plane','continue','scale-comment-'||n,'1',t.plane_connection_id,('019f0006-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,$1,1,'owner',1,sha256(convert_to('synthetic command','UTF8')),transaction_timestamp() FROM generate_series(1,10000) n JOIN linex.tasks t ON t.id=('019f0000-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid").bind(f.user.user_id().as_uuid()).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.task_transition_intents(id,organization_id,project_id,task_id,task_revision,kind,available_at,attempt_type,settings_number,branch_lineage_id)
        SELECT ('019f0009-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid,t.organization_id,t.project_id,t.id,t.revision,
            'prepare_attempt',transaction_timestamp(),'readiness',t.settings_number,
            ('019f000a-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid
        FROM generate_series(1,10000) n JOIN linex.tasks t
          ON t.id=('019f0000-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid")
      .execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.task_git_observations(organization_id,project_id,task_id,task_revision,branch_lineage_id,repository_id,connection_id,pull_request_number,head_sha)
        SELECT i.organization_id,i.project_id,i.task_id,i.task_revision,i.branch_lineage_id,$1,$2,n,repeat('a',40)
        FROM generate_series(1,10000) n JOIN linex.task_transition_intents i
          ON i.id=('019f0009-0000-7000-8000-'||lpad(n::text,12,'0'))::uuid")
      .bind(f.mappings.github_repository_id.to_string()).bind(f.mappings.github_connection_id.as_uuid())
      .execute(&mut *tx).await.unwrap();
    tx.execute("SET CONSTRAINTS ALL IMMEDIATE").await.unwrap();
    tx.execute("ALTER TABLE linex.provider_delivery_identities ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.tasks ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_events ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_deliveries ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_commands ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.execution_snapshots ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.execution_snapshot_items ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.executions ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.execution_events ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.execution_runtime ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.execution_results ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_transition_intents ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_git_observations ENABLE ROW LEVEL SECURITY;").await.unwrap();
    tx.execute("SET CONSTRAINTS ALL IMMEDIATE").await.unwrap();
    tx.commit().await.unwrap();
    c.execute("ANALYZE linex.tasks; ANALYZE linex.task_events; ANALYZE linex.task_deliveries; ANALYZE linex.task_commands; ANALYZE linex.execution_snapshots; ANALYZE linex.execution_snapshot_items; ANALYZE linex.executions; ANALYZE linex.execution_events; ANALYZE linex.execution_runtime; ANALYZE linex.execution_results; ANALYZE linex.task_transition_intents; ANALYZE linex.task_git_observations;").await.unwrap();
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM linex.tasks WHERE organization_id=$1 AND project_id=$2",
    )
    .bind(f.owner.organization_id().as_uuid())
    .bind(project.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert!(count >= 10_000);
    let plan:Vec<String>=sqlx::query_scalar("EXPLAIN (FORMAT TEXT) SELECT count(*) FROM linex.tasks WHERE organization_id=$1 AND project_id=$2 AND lifecycle_state NOT IN ('completed','canceled','failed')").bind(f.owner.organization_id().as_uuid()).bind(project.as_uuid()).fetch_all(&mut *tx).await.unwrap();
    assert!(
        plan.join("\n").contains("tasks_nonterminal_project"),
        "{plan:?}"
    );
    let task: TaskId = "019f0000-0000-7000-8000-000000005000".parse().unwrap();
    let execution: ExecutionId = "019f0001-0000-7000-8000-000000005000".parse().unwrap();
    let plan:Vec<String>=sqlx::query_scalar("EXPLAIN (FORMAT TEXT) SELECT settings_revision_id FROM linex.executions WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 ORDER BY attempt_number DESC LIMIT 1").bind(f.owner.organization_id().as_uuid()).bind(project.as_uuid()).bind(task.as_uuid()).fetch_all(&mut *tx).await.unwrap();
    assert!(plan.join("\n").contains("Index"), "{plan:?}");
    assert!(
        !plan.join("\n").contains("Seq Scan on executions"),
        "{plan:?}"
    );
    let plan:Vec<String>=sqlx::query_scalar("EXPLAIN (FORMAT TEXT) SELECT id,kind,prior_revision,revision,phase,fence,assignment_id,deadline,started_at,ended_at,recorded_at AS updated_at FROM linex.execution_events WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND execution_id=$4 ORDER BY revision").bind(f.owner.organization_id().as_uuid()).bind(project.as_uuid()).bind(task.as_uuid()).bind(execution.as_uuid()).fetch_all(&mut *tx).await.unwrap();
    assert!(plan.join("\n").contains("Index"), "{plan:?}");
    assert!(
        !plan.join("\n").contains("Seq Scan on execution_events"),
        "{plan:?}"
    );
    for (query, relation) in [
        (
            sqlx::query_scalar::<_, String>(
                "EXPLAIN (FORMAT TEXT) SELECT settings_number FROM linex.task_transition_intents WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND kind='prepare_attempt' ORDER BY task_revision DESC LIMIT 1",
            ),
            "task_transition_intents",
        ),
        (
            sqlx::query_scalar::<_, String>(
                "EXPLAIN (FORMAT TEXT) SELECT head_sha FROM linex.task_git_observations WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 ORDER BY task_revision DESC LIMIT 1",
            ),
            "task_git_observations",
        ),
    ] {
        let plan: Vec<String> = query
            .bind(f.owner.organization_id().as_uuid())
            .bind(project.as_uuid())
            .bind(task.as_uuid())
            .fetch_all(&mut *tx)
            .await
            .unwrap();
        let plan = plan.join("\n");
        assert!(
            plan.contains(&format!("on {relation}"))
                && !plan.contains(&format!("Seq Scan on {relation}")),
            "{plan}"
        );
    }
    tx.commit().await.unwrap();
    verify_pinned_merge_settings_plan(f, project, task).await;
    verify_api_keyset(f, project).await;
    verify_codex_queue_plan(f, task).await;
    assert_eq!(
        WorkflowRepository::reconstruct_execution(f.second.as_ref(), f.source, task, execution)
            .await
            .unwrap()
            .phase,
        ExecutionPhase::Succeeded
    );
}

async fn verify_codex_queue_plan(f: &Fixture, after: TaskId) {
    const EXPLAIN_QUEUE_PAGE: &str = concat!("EXPLAIN ", include_str!("codex_queue_page.sql"));
    let org = f.owner.organization_id();
    let mut tx =
        crate::context::begin_codex_queue_tenant(&f.first.pool, org, CorrelationId::generate())
            .await
            .unwrap();
    let plan = sqlx::query_scalar::<_, String>(EXPLAIN_QUEUE_PAGE)
        .bind(org.as_uuid())
        .bind(after.as_uuid())
        .bind(16_i64)
        .fetch_all(&mut *tx)
        .await
        .unwrap()
        .join("\n");
    assert!(plan.contains("tasks_codex_queue"), "{plan}");
}

async fn verify_pinned_merge_settings_plan(f: &Fixture, project: ProjectId, task: TaskId) {
    const EXPLAIN_MERGE_PIN: &str = concat!("EXPLAIN ", include_str!("transitions/merge_pin.sql"));
    let org = f.owner.organization_id();
    let mut tx = crate::context::begin_test_context(
        &f.first.pool,
        "tenant",
        org.to_string(),
        String::new(),
        "manager",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    sqlx::query(
        "SELECT pg_catalog.set_config('linex.workflow_project',$1,true),
                        pg_catalog.set_config('linex.merge_settings_task',$2,true)",
    )
    .bind(project.to_string())
    .bind(task.to_string())
    .execute(&mut *tx)
    .await
    .unwrap();
    let plan: Vec<String> = sqlx::query_scalar(EXPLAIN_MERGE_PIN)
        .bind(org.as_uuid())
        .bind(project.as_uuid())
        .bind(task.as_uuid())
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    let plan = plan.join("\n");
    assert!(
        plan.contains("Index") && !plan.contains("Seq Scan on tasks"),
        "{plan}"
    );
    tx.commit().await.unwrap();
}

async fn verify_api_keyset(f: &Fixture, project: ProjectId) {
    use linex_application::workflow::queries::{TaskPageQuery, TaskPageSize, TaskQueries};
    let filters = TaskPageQuery {
        project: Some(project),
        lifecycle: None,
        author: None,
        search: None,
        after: None,
        size: TaskPageSize::new(25).unwrap(),
    };
    let page = f
        .second
        .list_tasks(f.owner.member(), filters.clone())
        .await
        .unwrap();
    assert_eq!(page.items.len(), 25);
    let last = page.items.last().unwrap().position();
    let filters = TaskPageQuery {
        after: Some(last),
        ..filters
    };
    let page = f
        .second
        .list_tasks(f.owner.member(), filters.clone())
        .await
        .unwrap();
    let first = page.items[0].position();
    assert_eq!(first.created_at, last.created_at);
    assert!(first.id > last.id);
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let plan = crate::workflow::explain_list(&mut tx, f.owner.organization_id(), &filters)
        .await
        .unwrap()
        .join("\n");
    assert!(
        plan.contains("tasks_api_project_list") || plan.contains("tasks_api_list"),
        "{plan}"
    );
    assert!(!plan.contains("Seq Scan on tasks"), "{plan}");
    tx.commit().await.unwrap();
}
