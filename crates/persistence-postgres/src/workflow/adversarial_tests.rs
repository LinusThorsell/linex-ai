use super::*;
use sqlx::Executor;
pub(super) async fn run(f: &Fixture) {
    immutable_and_rollback(f).await;
    scoped_references_and_guards(f).await;
    developer_viewer_revocation(f).await;
    inconsistent_facts(f).await;
}
#[allow(
    clippy::too_many_lines,
    reason = "one injected audit failure qualifies rollback of each atomic persistence class"
)]
async fn immutable_and_rollback(f: &Fixture) {
    let t = WorkflowRepository::create_task(f.first.as_ref(), f.grant, f.seed("rollback-task"))
        .await
        .unwrap();
    let seed = f.execution(t.id, t.revision);
    let id = seed.id;
    let p = WorkflowRepository::create_execution(f.first.as_ref(), f.grant, seed)
        .await
        .unwrap();
    for query in [
        "UPDATE linex.executions SET requested_cli='tampered'",
        "UPDATE linex.execution_snapshots SET created_at=clock_timestamp()",
        "UPDATE linex.execution_snapshot_items SET content='tampered'",
        "UPDATE linex.execution_events SET reason_code='tampered'",
        "UPDATE linex.execution_assignments SET fence=999",
        "UPDATE linex.execution_stage_results SET summary='tampered'",
        "UPDATE linex.execution_results SET sealed_summary='tampered'",
        "UPDATE linex.execution_corrections SET reason='tampered'",
        "UPDATE linex.task_events SET reason_code='tampered'",
        "UPDATE linex.task_commands SET source_version='tampered'",
        "UPDATE linex.task_deliveries SET source_version='tampered'",
        "DELETE FROM linex.tasks",
        "DELETE FROM linex.executions",
        "DELETE FROM linex.execution_snapshots",
        "DELETE FROM linex.execution_snapshot_items",
        "DELETE FROM linex.execution_events",
        "DELETE FROM linex.execution_assignments",
        "DELETE FROM linex.execution_stage_results",
        "DELETE FROM linex.execution_results",
        "DELETE FROM linex.execution_corrections",
        "DELETE FROM linex.execution_runtime",
        "DELETE FROM linex.task_events",
        "DELETE FROM linex.task_commands",
        "DELETE FROM linex.task_deliveries",
    ] {
        let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
            .await
            .unwrap();
        let error = tx.execute(query).await.unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().code().as_deref(),
            Some("42501"),
            "immutable ACL: {query}"
        );
        tx.rollback().await.unwrap();
    }
    // A trusted migration fixture injects a failure after every intended DML.
    let execution_target = WorkflowRepository::create_task(
        f.first.as_ref(),
        f.grant,
        f.seed("execution-rollback-target"),
    )
    .await
    .unwrap();
    let failed_definition = f.execution(execution_target.id, execution_target.revision);
    let mut owner = migration_connection(&f.migration).await;
    owner.execute("ALTER TABLE linex.audit_events ADD CONSTRAINT workflow_injected_failure CHECK (action NOT LIKE 'workflow.%') NOT VALID").await.unwrap();
    assert!(
        PlatformWorkflowRepository::task_status_as_admin(
            f.first.as_ref(),
            f.scoped_admin,
            AdministrativeReason::new("Synthetic audit rollback").unwrap(),
            f.grant.scope().project_id().unwrap(),
            t.id
        )
        .await
        .is_err()
    );
    let failed_seed = f.seed("rollback-new-task");
    assert!(
        WorkflowRepository::create_task(f.first.as_ref(), f.grant, failed_seed.clone())
            .await
            .is_err()
    );
    let failed_execution = failed_definition.clone();
    assert!(
        WorkflowRepository::create_execution(f.first.as_ref(), f.grant, failed_execution)
            .await
            .is_err()
    );
    let terminal = f
        .write(
            t.id,
            id,
            p,
            ExecutionAppend::Terminal {
                outcome: ExecutionPhase::Canceled,
            },
        )
        .await;
    assert!(
        WorkflowRepository::append_execution(f.first.as_ref(), f.grant, terminal)
            .await
            .is_err()
    );
    let mut stage = f.write(t.id, id, p, ExecutionAppend::Stage).await;
    stage.stage = Some(StageRecord {
        stage: Stage::Validation,
        disposition: StageDisposition::NotConfigured,
        exit_code: None,
        base_sha: None,
        initial_sha: None,
        local_sha: None,
        pushed_sha: None,
        remote_sha: None,
        resolved_cli: None,
        resolved_model: None,
        resolved_reasoning: None,
        summary: "validation not configured".into(),
    });
    assert!(
        WorkflowRepository::append_execution(f.first.as_ref(), f.grant, stage)
            .await
            .is_err()
    );
    let c = ExecutionCorrection {
        id: DomainEventId::generate(),
        task_id: t.id,
        execution_id: id,
        target: CorrectionTarget::Definition,
        predecessor_id: None,
        reason: "Synthetic rollback".into(),
        replacement_summary: "Never committed".into(),
    };
    assert!(
        WorkflowRepository::correct_execution(f.first.as_ref(), f.grant, c)
            .await
            .is_err()
    );
    let command = CommandRecord {
        id: DomainEventId::generate(),
        task_id: t.id,
        expected_revision: f.revision(t.id).await,
        origin: WorkflowOrigin::Ui,
        kind: TaskCommandKind::Continue,
        source_id: "rollback-command".into(),
        source_version: Some("1".into()),
        provider_actor_id: None,
        delivery_id: None,
        fingerprint: [5; 32],
        instruction: None,
        head_sha: None,
    };
    assert!(
        WorkflowRepository::record_command(f.first.as_ref(), f.grant, command)
            .await
            .is_err()
    );
    owner
        .execute("ALTER TABLE linex.audit_events DROP CONSTRAINT workflow_injected_failure")
        .await
        .unwrap();
    assert_eq!(
        WorkflowRepository::reconstruct_execution(f.second.as_ref(), f.source, t.id, id)
            .await
            .unwrap(),
        p
    );
    assert_eq!(f.revision(t.id).await.get(), 2);
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let counts:(i64,i64,i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM linex.tasks WHERE id=$1),(SELECT count(*) FROM linex.executions WHERE task_id=$2),(SELECT count(*) FROM linex.execution_events WHERE execution_id=$3),(SELECT count(*) FROM linex.execution_results WHERE execution_id=$3),(SELECT count(*) FROM linex.execution_stage_results WHERE execution_id=$3),(SELECT count(*) FROM linex.execution_corrections WHERE execution_id=$3)").bind(failed_seed.id.as_uuid()).bind(t.id.as_uuid()).bind(id.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(counts, (0, 1, 1, 0, 0, 0));
    let extra:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM linex.execution_snapshots WHERE task_id=$1),(SELECT count(*) FROM linex.execution_snapshot_items WHERE task_id=$1),(SELECT count(*) FROM linex.task_commands WHERE task_id=$1)").bind(t.id.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(extra, (1, 1, 0));
    tx.commit().await.unwrap();
    let mut verify = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let absence:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM linex.execution_snapshots WHERE task_id=$1),(SELECT count(*) FROM linex.executions WHERE task_id=$1),(SELECT count(*) FROM linex.execution_runtime WHERE task_id=$1)").bind(execution_target.id.as_uuid()).fetch_one(&mut *verify).await.unwrap();
    assert_eq!(absence, (0, 0, 0));
    verify.commit().await.unwrap();
    assert_eq!(
        f.revision(execution_target.id).await,
        execution_target.revision
    );
    WorkflowRepository::create_execution(f.first.as_ref(), f.grant, failed_definition)
        .await
        .unwrap();
    // Snapshot membership is sealed once the insert-once definition references it.
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let error=sqlx::query("INSERT INTO linex.execution_snapshot_items(id,organization_id,project_id,task_id,snapshot_id,ordinal,kind,source_identity,content_sha256,content) SELECT $1,organization_id,project_id,task_id,snapshot_id,99,'plane_title','late',$2,'late' FROM linex.executions WHERE id=$3").bind(DomainEventId::generate().as_uuid()).bind([0_u8;32].as_slice()).bind(id.as_uuid()).execute(&mut *tx).await.unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("42501")
    );
    tx.rollback().await.unwrap();
}
#[allow(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    reason = "scope substitutions share one constrained aggregate fixture"
)]
async fn scoped_references_and_guards(f: &Fixture) {
    let t = WorkflowRepository::create_task(f.first.as_ref(), f.grant, f.seed("guard-task"))
        .await
        .unwrap();
    let config = ProjectRepository::configuration(f.first.as_ref(), f.config)
        .await
        .unwrap();
    assert_eq!(
        ProjectRepository::edit(
            f.first.as_ref(),
            f.config,
            EditProjectCommand {
                expected: config.project.revision,
                name: config.project.name.clone(),
                mappings: None
            }
        )
        .await
        .unwrap_err(),
        ProjectFailure::Policy(ProjectPolicyError::NonterminalTasks)
    );
    let foreign = ProjectSettingsRepository::current(f.first.as_ref(), f.foreign_config)
        .await
        .unwrap()
        .head
        .unwrap();
    assert!(
        WorkflowRepository::create_task(
            f.first.as_ref(),
            f.grant,
            TaskSeed {
                settings_revision: foreign.id,
                ..f.seed("foreign-settings")
            }
        )
        .await
        .is_err()
    );
    assert!(
        WorkflowRepository::create_task(f.first.as_ref(), f.foreign, f.seed("foreign-project"))
            .await
            .is_err()
    );
    let seed = f.execution(t.id, t.revision);
    assert!(
        WorkflowRepository::create_execution(f.first.as_ref(), f.foreign, seed.clone())
            .await
            .is_err()
    );
    let id = seed.id;
    let p = WorkflowRepository::create_execution(f.first.as_ref(), f.grant, seed)
        .await
        .unwrap();
    let bad = f
        .write(
            t.id,
            id,
            p,
            ExecutionAppend::Epoch {
                id: DomainEventId::generate(),
                revoked: false,
            },
        )
        .await;
    assert!(
        WorkflowRepository::append_execution(f.first.as_ref(), f.foreign, bad)
            .await
            .is_err()
    );
    let revoked = f
        .append(
            t.id,
            id,
            p,
            ExecutionAppend::Epoch {
                id: DomainEventId::generate(),
                revoked: true,
            },
        )
        .await;
    assert!(revoked.assignment_id.is_none());
    let ended = f
        .append(
            t.id,
            id,
            revoked,
            ExecutionAppend::Terminal {
                outcome: ExecutionPhase::Canceled,
            },
        )
        .await;
    assert_eq!(
        WorkflowRepository::reconstruct_execution(f.second.as_ref(), f.source, t.id, id)
            .await
            .unwrap(),
        ended
    );
    // Retry keeps the old settings, restart records a distinct definition and
    // latest head; creation-time retention never changes with later defaults.
    let head = ProjectSettingsRepository::current(f.first.as_ref(), f.config)
        .await
        .unwrap();
    let previous = head.head.unwrap();
    let mut next_requested = previous.requested.clone();
    next_requested.retention_days = linex_domain::Setting::Override(14);
    let latest = ProjectSettingsRepository::replace(
        f.first.as_ref(),
        f.config,
        ReplaceProjectSettings {
            expected_project_revision: head.project_revision,
            expected_settings_number: Some(previous.number),
            requested: next_requested,
        },
    )
    .await
    .unwrap();
    let mut wrong = f.execution(t.id, f.revision(t.id).await);
    wrong.attempt_type = AttemptType::Retry;
    wrong.settings_revision = latest.id;
    wrong.settings_number = latest.number;
    assert!(
        WorkflowRepository::create_execution(f.first.as_ref(), f.grant, wrong.clone())
            .await
            .is_err()
    );
    wrong.attempt_type = AttemptType::Restart;
    wrong.retention_days = 14;
    let restart_id = wrong.id;
    let restarted = WorkflowRepository::create_execution(f.first.as_ref(), f.grant, wrong)
        .await
        .unwrap();
    f.append(
        t.id,
        restart_id,
        restarted,
        ExecutionAppend::Terminal {
            outcome: ExecutionPhase::Canceled,
        },
    )
    .await;
    let mut retained = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let facts:(i32,i32,i64,String)=sqlx::query_as("SELECT old.retention_days,new.retention_days,extract(epoch FROM (r.retention_deadline-r.ended_at))::bigint,i.content FROM linex.executions old JOIN linex.execution_results r ON r.execution_id=old.id JOIN linex.executions new ON new.task_id=old.task_id JOIN linex.execution_snapshot_items i ON i.snapshot_id=old.snapshot_id WHERE old.id=$1 AND new.id=$2").bind(id.as_uuid()).bind(restart_id.as_uuid()).fetch_one(&mut *retained).await.unwrap();
    assert_eq!(
        facts,
        (
            30,
            14,
            30 * 86_400,
            "Synthetic immutable Plane title".into()
        )
    );
    retained.commit().await.unwrap();
    let config = ProjectRepository::configuration(f.first.as_ref(), f.config)
        .await
        .unwrap();
    assert_eq!(
        ProjectRepository::transition(
            f.first.as_ref(),
            f.config,
            TransitionProjectCommand {
                expected: config.project.revision,
                transition: ProjectTransition::Enable,
                typed_name: None
            }
        )
        .await
        .unwrap_err(),
        ProjectFailure::Policy(ProjectPolicyError::NotReady)
    );
    assert!(
        config
            .blockers
            .contains(&ProjectReadinessBlocker::CodexCredentialPending)
    );
    // This package has no public mechanism to make credentials/workers/artifacts
    // real. Prove the structural guards independently of immutable UPDATE ACLs.
    let mut c = migration_connection(&f.migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.execution_assignments DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let e=sqlx::query("INSERT INTO linex.execution_assignments(id,organization_id,project_id,task_id,execution_id,epoch,fence,disposition,worker_id,recorded_at) VALUES($1,$2,$3,$4,$5,999,999,'reserved',$6,clock_timestamp())").bind(DomainEventId::generate().as_uuid()).bind(f.owner.organization_id().as_uuid()).bind(f.grant.scope().project_id().unwrap().as_uuid()).bind(t.id.as_uuid()).bind(id.as_uuid()).bind(DomainEventId::generate().as_uuid()).execute(&mut *tx).await.unwrap_err();
    assert_eq!(
        e.as_database_error().unwrap().code().as_deref(),
        Some("23514")
    );
    tx.rollback().await.unwrap();
    assert!(
        WorkflowRepository::create_execution(
            f.first.as_ref(),
            f.grant,
            ExecutionSeed {
                settings_revision: foreign.id,
                settings_number: foreign.number,
                attempt_type: AttemptType::Retry,
                ..f.execution(t.id, f.revision(t.id).await)
            }
        )
        .await
        .is_err()
    );
}
#[allow(
    clippy::too_many_lines,
    clippy::many_single_char_names,
    reason = "role lifecycle must remain one sequential revocation fixture"
)]
async fn developer_viewer_revocation(f: &Fixture) {
    let member = f
        .first
        .add_membership_as_owner(
            f.owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("w-member@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(24),
            },
        )
        .await
        .unwrap()
        .membership;
    let project = f.grant.scope().project_id().unwrap();
    let roles =
        authorize_project::<ManageProjectRoleAssignments>(f.first.as_ref(), f.user, project)
            .await
            .unwrap();
    let a = f
        .first
        .add_project_role(
            roles,
            None,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: member.id,
                role: ProjectRole::Developer,
                idempotency: test_idempotency(25),
            },
        )
        .await
        .unwrap()
        .assignment;
    let developer = authorize_project::<StartTask>(f.first.as_ref(), f.member, project)
        .await
        .unwrap();
    let view =
        authorize_project::<ViewProjectOperationalStatus>(f.first.as_ref(), f.member, project)
            .await
            .unwrap();
    let developer_source =
        authorize_project::<ViewProjectSourceContent>(f.first.as_ref(), f.member, project)
            .await
            .unwrap();
    // Use a fresh current settings pin after the restart test changed the head.
    let h = ProjectSettingsRepository::current(f.first.as_ref(), f.config)
        .await
        .unwrap()
        .head
        .unwrap();
    let t = WorkflowRepository::create_task(
        f.first.as_ref(),
        f.grant,
        TaskSeed {
            settings_revision: h.id,
            settings_number: h.number,
            ..f.seed("developer-task")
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
    let p = WorkflowRepository::create_execution(f.first.as_ref(), developer, seed)
        .await
        .unwrap();
    let terminal = f
        .write(
            t.id,
            id,
            p,
            ExecutionAppend::Terminal {
                outcome: ExecutionPhase::Feedback,
            },
        )
        .await;
    WorkflowRepository::append_execution(f.first.as_ref(), developer, terminal)
        .await
        .unwrap();
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, developer.tenant_context())
        .await
        .unwrap();
    let e = sqlx::query("UPDATE linex.projects SET display_name='unauthorized' WHERE id=$1")
        .bind(project.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap_err();
    assert_eq!(
        e.as_database_error().unwrap().code().as_deref(),
        Some("42501")
    );
    tx.rollback().await.unwrap();
    f.second
        .change_project_role(roles, None, a.id, a.revision, ProjectRole::Viewer)
        .await
        .unwrap();
    assert!(
        authorize_project::<StartTask>(f.first.as_ref(), f.member, project)
            .await
            .is_err()
    );
    assert_eq!(
        WorkflowRepository::reconstruct_execution(f.first.as_ref(), developer_source, t.id, id)
            .await
            .unwrap_err(),
        WorkflowFailure::Access(TenancyFailure::Forbidden)
    );
    assert_eq!(
        WorkflowRepository::task_status(f.second.as_ref(), view, t.id)
            .await
            .unwrap()
            .id,
        t.id
    );
    let mut tx = crate::context::begin_active_tenant(&f.second.pool, view.tenant_context())
        .await
        .unwrap();
    let counts:(i64,i64,i64,i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM linex.tasks),(SELECT count(*) FROM linex.execution_snapshots),(SELECT count(*) FROM linex.execution_snapshot_items),(SELECT count(*) FROM linex.execution_results),(SELECT count(*) FROM linex.task_commands)").fetch_one(&mut *tx).await.unwrap();
    assert!(counts.0 > 0);
    assert_eq!((counts.1, counts.2, counts.3, counts.4), (0, 0, 0, 0));
    tx.commit().await.unwrap();
    let scoped = f.scoped_admin;
    let reason = AdministrativeReason::new("Inspect synthetic workflow status").unwrap();
    assert_eq!(
        PlatformWorkflowRepository::task_status_as_admin(
            f.first.as_ref(),
            scoped,
            reason.clone(),
            project,
            t.id
        )
        .await
        .unwrap()
        .id,
        t.id
    );
    assert!(
        PlatformWorkflowRepository::task_status_as_admin(
            f.first.as_ref(),
            f.admin,
            reason,
            project,
            t.id
        )
        .await
        .is_err()
    );
    // Two tasks in one project must remain distinguishable in the admin audit.
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let another: uuid::Uuid = sqlx::query_scalar(
        "SELECT id FROM linex.tasks WHERE project_id=$1 AND id<>$2 ORDER BY id LIMIT 1",
    )
    .bind(project.as_uuid())
    .bind(t.id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let another = TaskId::from_uuid(another).unwrap();
    PlatformWorkflowRepository::task_status_as_admin(
        f.second.as_ref(),
        scoped,
        AdministrativeReason::new("Inspect synthetic workflow status").unwrap(),
        project,
        another,
    )
    .await
    .unwrap();
    let mut connection = migration_connection(&f.migration).await;
    let mut tx = connection.begin().await.unwrap();
    sqlx::query("ALTER TABLE linex.audit_events DISABLE ROW LEVEL SECURITY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let rows=sqlx::query("SELECT actor_user_id,organization_id,project_id,target_type,target_id,reason,correlation_id,after_state::text AS after_state,occurred_at FROM linex.audit_events WHERE action='workflow.read_as_admin' AND correlation_id=$1 ORDER BY occurred_at")
        .bind(scoped.correlation_id().as_uuid()).fetch_all(&mut *tx).await.unwrap();
    assert_eq!(rows.len(), 2);
    for (row, task) in rows.iter().zip([t.id, another]) {
        assert_eq!(
            row.get::<uuid::Uuid, _>("actor_user_id"),
            scoped.administrator_id().as_uuid()
        );
        assert_eq!(
            row.get::<uuid::Uuid, _>("organization_id"),
            f.owner.organization_id().as_uuid()
        );
        assert_eq!(row.get::<uuid::Uuid, _>("project_id"), project.as_uuid());
        assert_eq!(row.get::<String, _>("target_type"), "project");
        assert_eq!(row.get::<uuid::Uuid, _>("target_id"), project.as_uuid());
        assert_eq!(
            row.get::<String, _>("reason"),
            "Inspect synthetic workflow status"
        );
        assert_eq!(
            row.get::<uuid::Uuid, _>("correlation_id"),
            scoped.correlation_id().as_uuid()
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&row.get::<String, _>("after_state"))
                .unwrap(),
            serde_json::json!({"record_id":task.to_string()})
        );
        assert_eq!(
            row.get::<time::OffsetDateTime, _>("occurred_at").offset(),
            time::UtcOffset::UTC
        );
    }
    tx.rollback().await.unwrap();
}
#[allow(
    clippy::many_single_char_names,
    clippy::too_many_lines,
    reason = "synthetic corruption and restoration share one aggregate"
)]
async fn inconsistent_facts(f: &Fixture) {
    let h = ProjectSettingsRepository::current(f.first.as_ref(), f.config)
        .await
        .unwrap()
        .head
        .unwrap();
    let t = WorkflowRepository::create_task(
        f.first.as_ref(),
        f.grant,
        TaskSeed {
            settings_revision: h.id,
            settings_number: h.number,
            ..f.seed("corruption-task")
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
    let p = WorkflowRepository::create_execution(f.first.as_ref(), f.grant, seed)
        .await
        .unwrap();
    let mut c = migration_connection(&f.migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.execution_runtime DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("UPDATE linex.execution_runtime SET phase='implementing' WHERE execution_id=$1")
        .bind(id.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.execute("SET CONSTRAINTS ALL IMMEDIATE; ALTER TABLE linex.execution_runtime ENABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        WorkflowRepository::reconstruct_execution(f.first.as_ref(), f.source, t.id, id)
            .await
            .unwrap_err(),
        WorkflowFailure::History(HistoryError::Inconsistent)
    );
    let w = f
        .write(
            t.id,
            id,
            p,
            ExecutionAppend::Phase {
                phase: ExecutionPhase::Assessing,
                deadline: None,
            },
        )
        .await;
    assert_eq!(
        WorkflowRepository::append_execution(f.second.as_ref(), f.grant, w)
            .await
            .unwrap_err(),
        WorkflowFailure::History(HistoryError::Inconsistent)
    );
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.execution_runtime DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("UPDATE linex.execution_runtime SET phase='pending' WHERE execution_id=$1")
        .bind(id.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.execute("SET CONSTRAINTS ALL IMMEDIATE; ALTER TABLE linex.execution_runtime ENABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        WorkflowRepository::reconstruct_execution(f.second.as_ref(), f.source, t.id, id)
            .await
            .unwrap(),
        p
    );
    let mut write = f.write(t.id, id, p, ExecutionAppend::Stage).await;
    write.stage = Some(StageRecord {
        stage: Stage::Validation,
        disposition: StageDisposition::NotConfigured,
        exit_code: None,
        base_sha: None,
        initial_sha: None,
        local_sha: None,
        pushed_sha: None,
        remote_sha: None,
        resolved_cli: None,
        resolved_model: None,
        resolved_reasoning: None,
        summary: "validation not configured".into(),
    });
    let observed = WorkflowRepository::append_execution(f.first.as_ref(), f.grant, write)
        .await
        .unwrap();
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.execution_stage_results DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let saved:(uuid::Uuid,uuid::Uuid,time::OffsetDateTime)=sqlx::query_as("DELETE FROM linex.execution_stage_results WHERE execution_id=$1 RETURNING id,event_id,recorded_at").bind(id.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    tx.execute("SET CONSTRAINTS ALL IMMEDIATE; ALTER TABLE linex.execution_stage_results ENABLE ROW LEVEL SECURITY").await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        WorkflowRepository::reconstruct_execution(f.second.as_ref(), f.source, t.id, id)
            .await
            .unwrap_err(),
        WorkflowFailure::History(HistoryError::Inconsistent)
    );
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.execution_stage_results DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("INSERT INTO linex.execution_stage_results(id,organization_id,project_id,task_id,execution_id,event_id,stage,disposition,summary,recorded_at) VALUES($1,$2,$3,$4,$5,$6,'validation','not_configured','validation not configured',$7)").bind(saved.0).bind(f.owner.organization_id().as_uuid()).bind(f.grant.scope().project_id().unwrap().as_uuid()).bind(t.id.as_uuid()).bind(id.as_uuid()).bind(saved.1).bind(saved.2).execute(&mut *tx).await.unwrap();
    tx.execute("SET CONSTRAINTS ALL IMMEDIATE; ALTER TABLE linex.execution_stage_results ENABLE ROW LEVEL SECURITY").await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        WorkflowRepository::reconstruct_execution(f.first.as_ref(), f.source, t.id, id)
            .await
            .unwrap(),
        observed
    );
}
