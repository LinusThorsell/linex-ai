use super::*;
use linex_application::{
    authorize_organization_member,
    connections::{ConnectionAuthority, ConnectionRepository},
    tenancy::ProjectRoleAssignmentRecord,
    workflow::{
        operations::{
            BrowserTaskOperations, CommandProgress, PlatformTaskOperationQueries,
            TaskOperationQueries,
        },
        queries::{
            PlatformTaskQueries, TaskPageQuery, TaskPageSize, TaskQueries, TimelineQuery,
            notification_candidates,
        },
        transitions::CommandFacts,
    },
};
use linex_domain::workflow::task::BranchRecovery;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn postgres_m4_6_contract() {
    let f = fixture().await;
    let a = f
        .first
        .create_task(f.grant, f.seed("read-synthetic-alpha"))
        .await
        .unwrap();
    let b = f
        .first
        .create_task(f.grant, f.seed("read-synthetic-beta"))
        .await
        .unwrap();
    let b = align_task_creation_times(&f, a, b).await;
    tied_task_pages(&f, a, b).await;

    let member = f.owner.member();
    let org = member.organization_id();
    let auth = f.first.membership_authorization(f.member, org).await;
    assert!(auth.is_err());
    let owner_auth = f.first.membership_authorization(f.user, org).await.unwrap();
    assert_eq!(
        authorize_organization_member(f.user, org, owner_auth)
            .unwrap()
            .membership_id(),
        member.membership_id()
    );

    let assignment = author_filter_uses_source_access(&f, a).await;
    developer_cannot_write_setup_head(&f, a).await;
    cancel_and_observe(&f, a).await;
    super::transitions::qualify_browser_merge(&f).await;
    super::transitions::qualify_browser_retry_evidence(&f).await;
    super::transitions::qualify_browser_commands_over_http(&f).await;
    notification_requires_current_recipient(&f, a, assignment).await;
    removed_connection_invalidates_eligibility(&f, b).await;
    assert_context_cleared(f.first.as_ref()).await;
    assert_context_cleared(f.second.as_ref()).await;
    f.first.close().await;
    f.second.close().await;
    github_removal_invalidates_browser_eligibility().await;
}

async fn tied_task_pages(f: &Fixture, a: TaskStatus, b: TaskStatus) {
    let member = f.owner.member();
    let [earlier_id, later_id] = if a.id < b.id {
        [a.id, b.id]
    } else {
        [b.id, a.id]
    };
    let query = TaskPageQuery {
        project: Some(a.project_id),
        lifecycle: Some(TaskLifecycle::Queued),
        author: None,
        search: Some("read-synthetic-".into()),
        after: None,
        size: TaskPageSize::new(1).unwrap(),
    };
    let first = f.second.list_tasks(member, query.clone()).await.unwrap();
    assert!(first.has_more);
    assert_eq!(first.items[0].status.id, earlier_id);
    assert!(first.items[0].priority.is_none());
    assert!(first.items[0].title.is_none());
    // Insert through another runtime pool while the client holds page one.
    let inserted = f
        .second
        .create_task(f.grant, f.seed("read-synthetic-after-page"))
        .await
        .unwrap();
    let second = f
        .first
        .list_tasks(
            member,
            TaskPageQuery {
                after: Some(first.items[0].position()),
                ..query.clone()
            },
        )
        .await
        .unwrap();
    assert!(second.has_more);
    assert_eq!(second.items[0].status.id, later_id);
    assert_eq!(
        first.items[0].status.created_at,
        second.items[0].status.created_at
    );
    assert_eq!(first.items[0].priority, second.items[0].priority);
    let third = f
        .second
        .list_tasks(
            member,
            TaskPageQuery {
                after: Some(second.items[0].position()),
                ..query.clone()
            },
        )
        .await
        .unwrap();
    assert!(!third.has_more);
    assert_eq!(third.items[0].status.id, inserted.id);
    let foreign = f.second.resolve_task(f.other.member(), a.id).await;
    assert_eq!(foreign, Err(TenancyFailure::NotFound.into()));

    let admin_page = f
        .first
        .list_tasks_as_admin(
            f.scoped_admin,
            AdministrativeReason::new("synthetic task review").unwrap(),
            query,
        )
        .await
        .unwrap();
    assert_eq!(admin_page.items[0], first.items[0]);
    assert_eq!(
        f.second
            .task_as_admin(
                f.admin,
                AdministrativeReason::new("synthetic task review").unwrap(),
                a.id
            )
            .await,
        Err(TenancyFailure::Forbidden.into())
    );
}

async fn align_task_creation_times(
    f: &Fixture,
    first: TaskStatus,
    second: TaskStatus,
) -> TaskStatus {
    use crate::tests::migration_connection;
    use sqlx::{Connection as _, Executor as _};

    // The runtime role cannot rewrite creation times. Set up tied legacy
    // timestamps through the disposable fixture before either pool reads them.
    let mut migration = migration_connection(&f.migration).await;
    let mut tx = migration.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.tasks NO FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let changed = sqlx::query(
        "UPDATE linex.tasks SET created_at=$4 WHERE organization_id=$1 AND project_id=$2 AND id=$3",
    )
    .bind(f.owner.organization_id().as_uuid())
    .bind(second.project_id.as_uuid())
    .bind(second.id.as_uuid())
    .bind(first.created_at.as_offset_datetime())
    .execute(&mut *tx)
    .await
    .unwrap();
    assert_eq!(changed.rows_affected(), 1);
    tx.execute("ALTER TABLE linex.tasks FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    TaskStatus {
        created_at: first.created_at,
        ..second
    }
}

pub(super) async fn seed_current_ticket_proof(f: &Fixture, task: TaskStatus) {
    let org = f.owner.member().organization_id();
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    sqlx::query(
        "UPDATE linex.tasks t SET work_item_eligibility='eligible',
          work_item_eligibility_revision=p.revision,work_item_eligibility_at=statement_timestamp(),
          work_item_eligibility_setup_at=statement_timestamp(),work_item_eligibility_setup_number=p.latest_setup_number
         FROM linex.projects p WHERE (t.organization_id,t.project_id)=(p.organization_id,p.id)
           AND t.organization_id=$1 AND t.project_id=$2 AND t.id=$3",
    )
    .bind(org.as_uuid())
    .bind(task.project_id.as_uuid())
    .bind(task.id.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

async fn removed_connection_invalidates_eligibility(f: &Fixture, task: TaskStatus) {
    seed_current_ticket_proof(f, task).await;
    let org = f.owner.organization_id();
    let mut tx = crate::context::begin_active_tenant(&f.second.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let incomplete = sqlx::query(
        "UPDATE linex.tasks SET work_item_eligibility_setup_at=NULL
         WHERE organization_id=$1 AND project_id=$2 AND id=$3",
    )
    .bind(org.as_uuid())
    .bind(task.project_id.as_uuid())
    .bind(task.id.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert_eq!(
        incomplete.as_database_error().unwrap().constraint(),
        Some("tasks_verified_ticket_shape")
    );
    tx.rollback().await.unwrap();

    let prior = f
        .second
        .developer_task(f.source, task.id)
        .await
        .unwrap()
        .task;
    assert!(prior.allowed_actions.contains(&TaskCommandKind::Continue));
    let authority = ConnectionAuthority::Owner(project_owner(&f.first, f.user, org).await);
    let connection = f.mappings.plane_connection_id;
    let revision = f
        .first
        .read(authority.clone(), connection)
        .await
        .unwrap()
        .revision;
    f.first
        .remove(authority, connection, revision)
        .await
        .unwrap();

    let after = f
        .second
        .developer_task(f.source, task.id)
        .await
        .unwrap()
        .task;
    assert_eq!(after.operational.status, task);
    assert!(!after.allowed_actions.contains(&TaskCommandKind::Continue));
}

async fn github_removal_invalidates_browser_eligibility() {
    use linex_application::project_setup::{
        service::{ProjectSetupRepository, StartProjectSetup},
        webhook::{CallbackLocator, ProjectWebhookRepository},
    };

    let f = fixture().await;
    let task = f
        .first
        .create_task(f.grant, f.seed("read-synthetic-alpha"))
        .await
        .unwrap();
    super::transitions::set_test_project_lifecycle(&f, task.project_id, "enabled").await;
    let project_revision = ProjectWebhookRepository::webhook(f.first.as_ref(), f.config)
        .await
        .unwrap()
        .project_revision;
    ProjectSetupRepository::start(
        f.first.as_ref(),
        f.config,
        StartProjectSetup {
            expected: project_revision,
            idempotency: test_idempotency(119),
            initial_locator: CallbackLocator::new([119; 32]),
        },
    )
    .await
    .unwrap();
    seed_current_ticket_proof(&f, task).await;
    author_filter_uses_source_access(&f, task).await;
    let source =
        authorize_project::<ViewProjectSourceContent>(f.second.as_ref(), f.member, task.project_id)
            .await
            .unwrap();
    let before = f.second.developer_task(source, task.id).await.unwrap().task;
    assert!(before.allowed_actions.contains(&TaskCommandKind::Continue));
    assert_github_binding_isolation(&f, source, task.project_id).await;

    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.config.tenant_context())
        .await
        .unwrap();
    sqlx::query("INSERT INTO linex.github_installation_routes (organization_id,connection_id,app_id,installation_id) VALUES ($1,$2,34000,34071)")
        .bind(f.owner.organization_id().as_uuid()).bind(f.mappings.github_connection_id.as_uuid())
        .execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    let selected = f.mappings.github_repository_id;
    apply_github_repository_removal(&f, selected + 1, 71).await;
    let unrelated = f.second.developer_task(source, task.id).await.unwrap().task;
    assert_eq!(unrelated.allowed_actions, before.allowed_actions);
    apply_github_repository_removal(&f, selected, 72).await;
    apply_github_repository_removal(&f, selected, 72).await;
    let after = f.second.developer_task(source, task.id).await.unwrap().task;
    assert_eq!(after.operational, before.operational);
    assert_eq!(after.allowed_actions, vec![TaskCommandKind::Cancel]);
    verify_git_removal_command_denial(&f, task, project_revision).await;
    if let Some(reader) = std::env::var_os("LINEX_TEST_TASK_HTTP_CONTRACT") {
        super::transitions::run_browser_http_child(
            &f,
            &reader,
            "task_git_removal_http_child",
            &[
                ("LINEX_TEST_TASK_HTTP_GIT_REMOVED", task.id.to_string()),
                ("LINEX_TEST_TASK_HTTP_ACTOR", f.member.user_id().to_string()),
            ],
        )
        .await;
        println!("M4.6 GitHub removal HTTP contract passed");
    }
    let mut tx = crate::context::begin_active_tenant(&f.second.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let intents: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.task_transition_intents WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND kind='prepare_attempt'")
        .bind(f.owner.organization_id().as_uuid()).bind(task.project_id.as_uuid()).bind(task.id.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(intents, 0);
    tx.commit().await.unwrap();
    f.first.close().await;
    f.second.close().await;
}

async fn assert_github_binding_isolation(
    f: &Fixture,
    source: AuthorizationGrant<ViewProjectSourceContent>,
    project: ProjectId,
) {
    let org = f.owner.organization_id().as_uuid();
    let mut tx = crate::context::begin_active_tenant(&f.second.pool, source.tenant_context())
        .await
        .unwrap();
    let catalog_visible: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM linex.github_repositories WHERE organization_id=$1 AND connection_id=$2 AND external_id=$3)",
    ).bind(org).bind(f.mappings.github_connection_id.as_uuid()).bind(f.mappings.github_repository_id)
      .fetch_one(&mut *tx).await.unwrap();
    assert!(!catalog_visible);
    let removed = sqlx::query(
        "DELETE FROM linex.project_task_git_bindings WHERE organization_id=$1 AND project_id=$2",
    )
    .bind(org)
    .bind(project.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap()
    .rows_affected();
    assert_eq!(removed, 0);
    tx.rollback().await.unwrap();

    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.config.tenant_context())
        .await
        .unwrap();
    let changed = sqlx::query("UPDATE linex.project_task_git_bindings SET invalidated=true WHERE organization_id=$1 AND project_id=$2")
        .bind(org).bind(project.as_uuid()).execute(&mut *tx).await.unwrap().rows_affected();
    assert_eq!(
        changed, 0,
        "an unchanged provider binding cannot be invalidated directly"
    );
    tx.rollback().await.unwrap();
}

async fn apply_github_repository_removal(f: &Fixture, repository: i64, delivery: u8) {
    use linex_application::{
        git_connections::lifecycle::GitLifecycleService,
        ports::providers::{
            ExternalId, GitInstallationWebhook, InstallationChange, InstallationEvent,
            ProviderFailure,
        },
    };

    struct VerifiedRemoval(i64);
    impl GitInstallationWebhook for VerifiedRemoval {
        fn verify_installation_event(
            &self,
            delivery: &str,
            event: &str,
            signature: &str,
            body: &[u8],
        ) -> Result<InstallationEvent, ProviderFailure> {
            assert_eq!(event, "installation_repositories");
            assert_eq!(signature, "synthetic-verified-proof");
            assert_eq!(body, b"synthetic repository removal");
            Ok(InstallationEvent {
                app_id: ExternalId::new("34000").unwrap(),
                installation_id: ExternalId::new("34071").unwrap(),
                account_id: ExternalId::new("34000").unwrap(),
                delivery_id: ExternalId::new(delivery).unwrap(),
                change: InstallationChange::RepositoriesRemoved(vec![
                    ExternalId::new(self.0.to_string()).unwrap(),
                ]),
            })
        }
    }

    GitLifecycleService {
        app_id: 34000,
        verifier: Arc::new(VerifiedRemoval(repository)),
        repository: f.first.clone(),
    }
    .handle(
        CorrelationId::generate(),
        &format!("10000000-0000-4000-8000-{delivery:012}"),
        "installation_repositories",
        "synthetic-verified-proof",
        b"synthetic repository removal",
        [delivery; 32],
    )
    .await
    .unwrap();
    let repository_unavailable = sqlx::query_scalar::<_, bool>(
        "SELECT invalidated_at IS NOT NULL FROM linex.github_repositories WHERE organization_id=$1 AND connection_id=$2 AND external_id=$3",
    );
    let mut tx = crate::context::begin_active_tenant(&f.second.pool, f.config.tenant_context())
        .await
        .unwrap();
    assert!(
        repository_unavailable
            .bind(f.owner.organization_id().as_uuid())
            .bind(f.mappings.github_connection_id.as_uuid())
            .bind(repository)
            .fetch_one(&mut *tx)
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
}

async fn verify_git_removal_command_denial(
    f: &Fixture,
    task: TaskStatus,
    project_revision: Revision,
) {
    use linex_application::{
        ports::providers::ExternalId, workflow::transitions::CurrentTaskTicket,
    };

    let grant = authorize_project::<StartTask>(f.second.as_ref(), f.member, task.project_id)
        .await
        .unwrap();
    let trigger = ExternalId::new("verified-trigger").unwrap();
    let item = super::transitions::work_item(f, "read-synthetic-alpha", &trigger);
    let result = f
        .second
        .execute_browser_command(
            grant,
            CommandRecord {
                id: DomainEventId::generate(),
                task_id: task.id,
                kind: TaskCommandKind::Continue,
                origin: WorkflowOrigin::Ui,
                expected_revision: task.revision,
                source_id: "git-removal-continue".into(),
                source_version: Some("browser-v1".into()),
                delivery_id: None,
                provider_actor_id: None,
                fingerprint: [73; 32],
                instruction: None,
                head_sha: None,
            },
            task.lifecycle,
            CommandFacts {
                ticket: Some(CurrentTaskTicket {
                    item: &item,
                    trigger_label: &trigger,
                    automation_identity: None,
                    project_revision,
                    task_revision: task.revision,
                }),
                branch: BranchRecovery::Unknown,
            },
        )
        .await;
    assert_eq!(result, Err(WorkflowFailure::PrerequisiteUnavailable));
}

async fn author_filter_uses_source_access(
    f: &Fixture,
    task: TaskStatus,
) -> ProjectRoleAssignmentRecord {
    const AUTHOR: &str = "synthetic-author-filter";
    let org = f.owner.member().organization_id();
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    sqlx::query("UPDATE linex.tasks SET work_item_author=$1 WHERE organization_id=$2 AND project_id=$3 AND id=$4")
        .bind(AUTHOR).bind(org.as_uuid()).bind(task.project_id.as_uuid()).bind(task.id.as_uuid())
        .execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();

    let membership = f
        .first
        .add_membership_as_owner(
            f.owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("w-member@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(111),
            },
        )
        .await
        .unwrap()
        .membership;
    let roles = authorize_project::<ManageProjectRoleAssignments>(
        f.first.as_ref(),
        f.user,
        task.project_id,
    )
    .await
    .unwrap();
    let viewer = f
        .first
        .add_project_role(
            roles,
            None,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: membership.id,
                role: ProjectRole::Viewer,
                idempotency: test_idempotency(112),
            },
        )
        .await
        .unwrap()
        .assignment;
    let auth = f
        .second
        .membership_authorization(f.member, org)
        .await
        .unwrap();
    let member = authorize_organization_member(f.member, org, auth).unwrap();
    let mut query = TaskPageQuery {
        project: Some(task.project_id),
        lifecycle: None,
        author: None,
        search: Some("read-synthetic-alpha".into()),
        after: None,
        size: TaskPageSize::new(1).unwrap(),
    };
    let unfiltered = f.second.list_tasks(member, query.clone()).await.unwrap();
    assert_eq!(unfiltered.items[0].status.id, task.id);
    query.author = Some(AUTHOR.into());
    let filtered = f.second.list_tasks(member, query.clone()).await.unwrap();
    assert!(filtered.items.is_empty());
    let assignment = f
        .first
        .change_project_role(
            roles,
            None,
            viewer.id,
            viewer.revision,
            ProjectRole::Developer,
        )
        .await
        .unwrap();
    let auth = f
        .second
        .membership_authorization(f.member, org)
        .await
        .unwrap();
    let developer = authorize_organization_member(f.member, org, auth).unwrap();
    assert_eq!(
        f.second.list_tasks(developer, query).await.unwrap().items[0]
            .status
            .id,
        task.id
    );
    assignment
}

async fn developer_cannot_write_setup_head(f: &Fixture, task: TaskStatus) {
    let source =
        authorize_project::<ViewProjectSourceContent>(f.second.as_ref(), f.member, task.project_id)
            .await
            .unwrap();
    let mut tx = crate::context::begin_active_tenant(&f.second.pool, source.tenant_context())
        .await
        .unwrap();
    let denied = sqlx::query(
        "UPDATE linex.projects SET latest_setup_number=1 WHERE organization_id=$1 AND id=$2",
    )
    .bind(f.owner.organization_id().as_uuid())
    .bind(task.project_id.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap_err();
    assert_eq!(
        denied.as_database_error().unwrap().code().as_deref(),
        Some("42501")
    );
    tx.rollback().await.unwrap();
}

async fn notification_requires_current_recipient(
    f: &Fixture,
    task: TaskStatus,
    assignment: ProjectRoleAssignmentRecord,
) {
    let recipient = authorize_project::<ViewProjectOperationalStatus>(
        f.second.as_ref(),
        f.member,
        task.project_id,
    )
    .await
    .unwrap();
    let query = TimelineQuery {
        after: Some(task.revision),
        size: TaskPageSize::new(1).unwrap(),
    };
    let first = notification_candidates(f.first.as_ref(), recipient, task.id, query)
        .await
        .unwrap();
    let replay = notification_candidates(f.second.as_ref(), recipient, task.id, query)
        .await
        .unwrap();
    assert_eq!(first.items.len(), 1);
    assert_eq!(first.items, replay.items);

    let roles = authorize_project::<ManageProjectRoleAssignments>(
        f.first.as_ref(),
        f.user,
        task.project_id,
    )
    .await
    .unwrap();
    f.first
        .remove_project_role(roles, None, assignment.id, assignment.revision)
        .await
        .unwrap();
    assert_eq!(
        notification_candidates(f.second.as_ref(), recipient, task.id, query)
            .await
            .unwrap_err(),
        TenancyFailure::Forbidden.into()
    );
}

async fn cancel_and_observe(f: &Fixture, task: TaskStatus) {
    let grant = authorize_project::<linex_application::CancelTask>(
        f.first.as_ref(),
        f.user,
        task.project_id,
    )
    .await
    .unwrap();
    let command = CommandRecord {
        id: DomainEventId::generate(),
        task_id: task.id,
        origin: WorkflowOrigin::Ui,
        kind: TaskCommandKind::Cancel,
        expected_revision: task.revision,
        source_id: "read-contract-cancel".into(),
        source_version: Some("browser-v1".into()),
        delivery_id: None,
        provider_actor_id: None,
        fingerprint: [92; 32],
        instruction: None,
        head_sha: None,
    };
    let facts = || CommandFacts {
        ticket: None,
        branch: BranchRecovery::Unknown,
    };
    let initial = f.first.viewer_task(f.view, task.id).await.unwrap();
    assert_eq!(initial.task.status.revision, task.revision);
    reject_command_audit(f, grant, &command).await;
    let receipt = f
        .first
        .execute_browser_command(grant, command.clone(), TaskLifecycle::Queued, facts())
        .await
        .unwrap();
    assert!(!receipt.replayed);
    let replay = f
        .second
        .execute_browser_command(grant, command.clone(), TaskLifecycle::Queued, facts())
        .await
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.command_id, receipt.command_id);
    let conflict = CommandRecord {
        fingerprint: [91; 32],
        ..command.clone()
    };
    assert_eq!(
        f.second
            .execute_browser_command(grant, conflict, TaskLifecycle::Queued, facts())
            .await,
        Err(WorkflowFailure::IdempotencyConflict),
    );
    let stale = CommandRecord {
        source_id: "old-revision-cancel".into(),
        ..command
    };
    assert_eq!(
        f.second
            .execute_browser_command(grant, stale, TaskLifecycle::Queued, facts())
            .await,
        Err(HistoryError::Stale.into()),
    );
    let operation = f
        .second
        .task_operation(f.source, task.id, receipt.command_id)
        .await
        .unwrap();
    assert_eq!(operation.accepted_revision, receipt.event_revision);
    assert_eq!(operation.progress, CommandProgress::Applied);
    audited_operation_read(f, task, receipt.command_id).await;
    let after = TimelineQuery {
        after: Some(initial.task.status.revision),
        size: TaskPageSize::new(10).unwrap(),
    };
    let operational = f
        .second
        .viewer_timeline(f.view, task.id, after)
        .await
        .unwrap();
    let developer = f
        .first
        .developer_timeline(f.source, task.id, after)
        .await
        .unwrap();
    assert_eq!(operational.items.len(), 1);
    assert_eq!(operational.items[0], developer.items[0].operational);
    assert_eq!(operational.items[0].lifecycle, TaskLifecycle::Canceled);
    assert_eq!(developer.items[0].command, Some(receipt.command_id));
    let notification = notification_candidates(f.second.as_ref(), f.view, task.id, after)
        .await
        .unwrap()
        .items[0];
    assert_eq!(notification.id, operational.items[0].id);
    assert_eq!(notification.target.organization, f.owner.organization_id());
    assert_eq!(notification.target.project, task.project_id);
    assert_eq!(notification.target.task, task.id);
}

async fn audited_operation_read(f: &Fixture, task: TaskStatus, operation: DomainEventId) {
    use crate::tests::migration_connection;
    use sqlx::{Connection as _, Executor as _};

    let reason = AdministrativeReason::new("Synthetic exact operation review").unwrap();
    let read = f
        .second
        .task_operation_as_admin(f.scoped_admin, reason.clone(), task.id, operation)
        .await
        .unwrap();
    assert_eq!(read.id, operation);
    assert_eq!(
        f.second
            .task_operation_as_admin(
                f.scoped_admin,
                reason.clone(),
                task.id,
                DomainEventId::generate()
            )
            .await,
        Err(TenancyFailure::NotFound.into()),
    );

    let mut migration = migration_connection(&f.migration).await;
    migration.execute(
        "ALTER TABLE linex.audit_events ADD CONSTRAINT fixture_reject_operation_audit
         CHECK (action <> 'workflow.read_as_admin' OR reason <> 'Synthetic exact operation review') NOT VALID",
    ).await.unwrap();
    let denied = f
        .first
        .task_operation_as_admin(f.scoped_admin, reason.clone(), task.id, operation)
        .await;
    migration
        .execute("ALTER TABLE linex.audit_events DROP CONSTRAINT fixture_reject_operation_audit")
        .await
        .unwrap();
    assert_eq!(denied, Err(HistoryError::InvalidInput.into()));

    let mut tx = migration.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.audit_events NO FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let rows: Vec<(uuid::Uuid, uuid::Uuid, uuid::Uuid, String, String)> = sqlx::query_as(
        "SELECT actor_user_id,organization_id,project_id,effective_scope,after_state::text FROM linex.audit_events
         WHERE correlation_id=$1 AND action='workflow.read_as_admin' AND reason=$2",
    )
    .bind(f.scoped_admin.correlation_id().as_uuid())
    .bind(reason.as_str())
    .fetch_all(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();
    let [(actor, org, project, scope, details)] = rows.as_slice() else {
        panic!("exactly one audit row must be committed before disclosure");
    };
    assert_eq!(*actor, f.scoped_admin.administrator_id().as_uuid());
    assert_eq!(*org, f.owner.organization_id().as_uuid());
    assert_eq!(*project, task.project_id.as_uuid());
    assert_eq!(scope, "platform_organization");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(details).unwrap(),
        serde_json::json!({"collection":"operation", "record_id":task.id, "operation_id":operation}),
    );
}

async fn reject_command_audit(
    f: &Fixture,
    grant: AuthorizationGrant<linex_application::CancelTask>,
    command: &CommandRecord,
) {
    use crate::tests::migration_connection;
    use sqlx::Executor as _;

    let mut migration = migration_connection(&f.migration).await;
    migration
        .execute(
            "ALTER TABLE linex.audit_events ADD CONSTRAINT fixture_reject_browser_command_audit
             CHECK (action <> 'workflow.command_record') NOT VALID",
        )
        .await
        .unwrap();
    let rejected = f
        .first
        .execute_browser_command(
            grant,
            command.clone(),
            TaskLifecycle::Queued,
            CommandFacts {
                ticket: None,
                branch: BranchRecovery::Unknown,
            },
        )
        .await;
    migration
        .execute(
            "ALTER TABLE linex.audit_events DROP CONSTRAINT fixture_reject_browser_command_audit",
        )
        .await
        .unwrap();
    assert_eq!(rejected, Err(HistoryError::InvalidInput.into()));
    assert_eq!(
        f.second
            .task_operation(f.source, command.task_id, command.id)
            .await,
        Err(TenancyFailure::NotFound.into()),
    );
    let timeline = f
        .second
        .viewer_timeline(
            f.view,
            command.task_id,
            TimelineQuery {
                after: Some(command.expected_revision),
                size: TaskPageSize::new(1).unwrap(),
            },
        )
        .await
        .unwrap();
    assert!(timeline.items.is_empty());
}
