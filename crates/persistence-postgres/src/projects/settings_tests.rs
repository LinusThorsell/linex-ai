//! Real runtime-role settings append, isolation, race and retention contracts.
use super::*;
use linex_application::{
    AuthorizationGrant, BoxFuture,
    project_settings::{
        PlatformProjectSettingsRepository, ProjectSettingsRepository, ReplaceProjectSettings,
        ScriptSyntaxValidator, SettingsFailure,
    },
};
use linex_domain::{ProjectSettings, Setting, SettingsDefaults};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Notify;

#[derive(Default)]
struct ParserFixture {
    armed: AtomicBool,
    reached: Notify,
    release: Notify,
}
impl ScriptSyntaxValidator for ParserFixture {
    fn validate<'a>(
        &'a self,
        field: &'static str,
        script: &'a str,
    ) -> BoxFuture<'a, Result<(), SettingsFailure>> {
        Box::pin(async move {
            if field == "bootstrap" && self.armed.swap(false, Ordering::SeqCst) {
                self.reached.notify_one();
                self.release.notified().await;
            }
            if script == "invalid syntax fixture" {
                Err(SettingsFailure::Syntax { field })
            } else {
                Ok(())
            }
        })
    }
}
fn replace_command(
    project_revision: i64,
    number: Option<i64>,
    instructions: &str,
) -> ReplaceProjectSettings {
    ReplaceProjectSettings {
        expected_project_revision: Revision::new(project_revision).unwrap(),
        expected_settings_number: number.map(|n| Revision::new(n).unwrap()),
        requested: ProjectSettings {
            agent_instructions: Setting::Override(instructions.into()),
            ..Default::default()
        },
    }
}
async fn audit_snapshot(migration: &str, project: ProjectId) -> (i64, String) {
    let mut c = migration_connection(migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.audit_events DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let result=sqlx::query_as("SELECT count(*),coalesce(string_agg(coalesce(before_state::text,'')||coalesce(after_state::text,''),''),'') FROM linex.audit_events WHERE project_id=$1 AND action='project.settings.replace'")
        .bind(project.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();
    result
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
#[allow(
    clippy::too_many_lines,
    reason = "one serialized fixture qualifies the immutable settings security and transaction matrix"
)]
async fn postgres_m3_5_contract() {
    let runtime_url = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    let migration_url = required_test_url("LINEX_TEST_DATABASE_MIGRATION_URL");
    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
    let syntax = Arc::new(ParserFixture::default());
    let first = Arc::new(
        PostgresPersistence::connect_lazy(
            runtime_options(&runtime_url),
            RuntimePoolConfig::new(4).unwrap(),
        )
        .unwrap()
        .with_project_settings(SettingsDefaults::v1(1, 7200), syntax.clone()),
    );
    let mut new_defaults = SettingsDefaults::v1(1, 7200);
    new_defaults.retention_days = 14;
    let second = Arc::new(
        PostgresPersistence::connect_lazy(
            runtime_options(&runtime_url),
            RuntimePoolConfig::new(4).unwrap(),
        )
        .unwrap()
        .with_project_settings(new_defaults, syntax.clone()),
    );
    let mut identities = Vec::new();
    for (id, login, email) in [
        (35001, "settings-admin", "s-admin@example.invalid"),
        (35002, "settings-owner", "s-owner@example.invalid"),
        (35003, "settings-other", "s-other@example.invalid"),
        (35004, "settings-member", "s-member@example.invalid"),
    ] {
        identities.push(
            first
                .resolve_and_refresh(provider_identity(id, login, Some((email, true))))
                .await
                .unwrap(),
        );
    }
    let actor = |i: usize| {
        AuthenticatedUserContext::from_authenticated_session(
            identities[i].user_id,
            CorrelationId::generate(),
        )
    };
    let admin = authorize_platform_administrator(
        actor(0),
        &identities[0],
        &BTreeSet::from([35001]),
        PlatformScope::Global,
    )
    .unwrap();
    let alpha = OrganizationId::generate();
    let beta = OrganizationId::generate();
    for (org, email, key) in [
        (alpha, "s-owner@example.invalid", 1),
        (beta, "s-other@example.invalid", 2),
    ] {
        first
            .create_organization(
                admin,
                CreateOrganizationCommand {
                    organization_id: org,
                    display_name: OrganizationName::new("Settings tenant").unwrap(),
                    first_membership_id: MembershipId::generate(),
                    first_owner_email: NormalizedEmail::new(email).unwrap(),
                    idempotency: test_idempotency(key),
                },
            )
            .await
            .unwrap();
    }
    let owner = project_owner(&first, actor(1), alpha).await;
    let other = project_owner(&first, actor(2), beta).await;
    let project = ProjectRepository::create(first.as_ref(), owner, command("Settings project", 3))
        .await
        .unwrap()
        .project;
    let grant = authorize_project::<ConfigureProjectSettings>(first.as_ref(), actor(1), project.id)
        .await
        .unwrap();
    let initial = ProjectSettingsRepository::current(first.as_ref(), grant)
        .await
        .unwrap();
    assert!(initial.head.is_none());
    assert_eq!(initial.project_revision.get(), 1);
    let r1 = ProjectSettingsRepository::replace(
        first.as_ref(),
        grant,
        replace_command(1, None, "source-content-canary"),
    )
    .await
    .unwrap();
    assert_eq!((r1.number.get(), r1.project_revision.get()), (1, 2));
    assert_eq!(r1.author, identities[1].user_id);
    assert_eq!(r1.effective.retention_days, 30);
    assert_eq!(
        r1.requested.agent_instructions,
        Setting::Override("source-content-canary".into())
    );
    assert!(r1.created_at >= project.created_at);
    // Empty default scripts do not make other packages ready.
    let blockers = ProjectRepository::configuration(first.as_ref(), grant)
        .await
        .unwrap()
        .blockers;
    for blocker in [
        ProjectReadinessBlocker::PlaneSetupPending,
        ProjectReadinessBlocker::CodexCredentialPending,
        ProjectReadinessBlocker::MachineSelectionPending,
    ] {
        assert!(blockers.contains(&blocker));
    }
    // Two replica pools: deliberately hold the first transaction inside its parser,
    // prove the competitor blocks, then release exactly one winning append.
    syntax.armed.store(true, Ordering::SeqCst);
    let p = first.clone();
    let winner = tokio::spawn(async move {
        ProjectSettingsRepository::replace(p.as_ref(), grant, replace_command(2, Some(1), "winner"))
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), syntax.reached.notified())
        .await
        .unwrap();
    let p = second.clone();
    let mut loser = tokio::spawn(async move {
        ProjectSettingsRepository::replace(p.as_ref(), grant, replace_command(2, Some(1), "loser"))
            .await
    });
    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut loser)
            .await
            .is_err()
    );
    syntax.release.notify_one();
    let r2 = winner.await.unwrap().unwrap();
    assert_eq!(r2.number.get(), 2);
    assert_eq!(
        loser.await.unwrap(),
        Err(SettingsFailure::Project(ProjectFailure::Policy(
            ProjectPolicyError::RevisionConflict
        )))
    );
    let history = ProjectSettingsRepository::history(second.as_ref(), grant, None, 1)
        .await
        .unwrap();
    assert!(history.has_more);
    assert_eq!(history.items, vec![r2.clone()]);
    assert_eq!(
        ProjectSettingsRepository::history(second.as_ref(), grant, Some(r2.number), 1)
            .await
            .unwrap()
            .items,
        vec![r1.clone()]
    );
    assert!(
        ProjectSettingsRepository::history(
            first.as_ref(),
            grant,
            Some(Revision::new(99).unwrap()),
            1
        )
        .await
        .is_err()
    );
    let r3 = ProjectSettingsRepository::replace(
        second.as_ref(),
        grant,
        replace_command(3, Some(2), "new defaults"),
    )
    .await
    .unwrap();
    assert_eq!(r3.effective.retention_days, 14);
    let old = ProjectSettingsRepository::history(second.as_ref(), grant, Some(r2.number), 25)
        .await
        .unwrap();
    assert_eq!(old.items, vec![r1.clone()]);
    assert_eq!(old.items[0].effective.retention_days, 30);
    // Invalid input and late audit failure leave all three authorities unchanged.
    let before = audit_snapshot(&migration_url, project.id).await;
    assert_eq!(before.0, 3);
    assert!(!before.1.contains("source-content-canary"));
    assert!(!before.1.contains("winner"));
    let mut invalid = replace_command(4, Some(3), "invalid");
    invalid.requested.validation.body = "invalid syntax fixture".into();
    assert_eq!(
        ProjectSettingsRepository::replace(first.as_ref(), grant, invalid).await,
        Err(SettingsFailure::Syntax {
            field: "validation"
        })
    );
    let mut c = migration_connection(&migration_url).await;
    c.execute("ALTER TABLE linex.audit_events ADD CONSTRAINT settings_fault CHECK (action<>'project.settings.replace') NOT VALID").await.unwrap();
    assert!(
        ProjectSettingsRepository::replace(
            first.as_ref(),
            grant,
            replace_command(4, Some(3), "rolled back")
        )
        .await
        .is_err()
    );
    c.execute("ALTER TABLE linex.audit_events DROP CONSTRAINT settings_fault")
        .await
        .unwrap();
    let unchanged = ProjectSettingsRepository::current(first.as_ref(), grant)
        .await
        .unwrap();
    assert_eq!(unchanged.project_revision.get(), 4);
    assert_eq!(unchanged.head, Some(r3.clone()));
    assert_eq!(audit_snapshot(&migration_url, project.id).await, before);
    assert_eq!(
        ProjectSettingsRepository::history(first.as_ref(), grant, None, 25)
            .await
            .unwrap()
            .items
            .len(),
        3
    );
    // Runtime privileges cannot rewrite or delete historical meaning.
    for statement in [
        "UPDATE linex.project_settings_revisions SET requested='{}'::jsonb",
        "DELETE FROM linex.project_settings_revisions",
    ] {
        let mut tx = crate::context::begin_member(first.test_pool(), owner.member())
            .await
            .unwrap();
        let e = tx.execute(statement).await.unwrap_err();
        assert_eq!(
            e.as_database_error().unwrap().code().as_deref(),
            Some("42501")
        );
        tx.rollback().await.unwrap();
    }
    // Cross-tenant and reused-pool contexts cannot read retained snapshots.
    let mut tx = crate::context::begin_member(first.test_pool(), other.member())
        .await
        .unwrap();
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM linex.project_settings_revisions WHERE project_id=$1",
    )
    .bind(project.id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(count, 0);
    tx.commit().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.project_settings_revisions")
        .fetch_one(first.test_pool())
        .await
        .unwrap();
    assert_eq!(count, 0);
    assert!(
        authorize_project::<ConfigureProjectSettings>(first.as_ref(), actor(2), project.id)
            .await
            .is_err()
    );
    // Operator read/write is current authority; downgrade immediately revokes a
    // previously issued sealed proof. Developer and Viewer cannot acquire it.
    let member = first
        .add_membership_as_owner(
            owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("s-member@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(4),
            },
        )
        .await
        .unwrap()
        .membership;
    let manager =
        authorize_project::<ManageProjectRoleAssignments>(first.as_ref(), actor(1), project.id)
            .await
            .unwrap();
    let mut assignment = first
        .add_project_role(
            manager,
            None,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: member.id,
                role: ProjectRole::Operator,
                idempotency: test_idempotency(5),
            },
        )
        .await
        .unwrap()
        .assignment;
    let operator =
        authorize_project::<ConfigureProjectSettings>(first.as_ref(), actor(3), project.id)
            .await
            .unwrap();
    assert!(
        ProjectSettingsRepository::current(second.as_ref(), operator)
            .await
            .is_ok()
    );
    let mut operator_command = replace_command(4, Some(3), "operator");
    operator_command.requested.secrets = vec![linex_domain::SecretReference {
        grant_id: linex_domain::SecretGrantId::generate(),
        version_id: linex_domain::SecretVersionId::generate(),
        environment_name: Some("APP_TOKEN".into()),
        stages: vec![linex_domain::EnvironmentStage::Validation],
    }];
    let rejected =
        ProjectSettingsRepository::replace(first.as_ref(), operator, operator_command).await;
    assert!(rejected.is_err());
    let r4 = ProjectSettingsRepository::replace(
        first.as_ref(),
        operator,
        replace_command(4, Some(3), "operator"),
    )
    .await
    .unwrap();
    for role in [ProjectRole::Developer, ProjectRole::Viewer] {
        assignment = first
            .change_project_role(manager, None, assignment.id, assignment.revision, role)
            .await
            .unwrap();
        assert!(
            authorize_project::<ConfigureProjectSettings>(first.as_ref(), actor(3), project.id)
                .await
                .is_err()
        );
        assert!(
            ProjectSettingsRepository::current(second.as_ref(), operator)
                .await
                .is_err()
        );
        assert!(
            ProjectSettingsRepository::replace(
                second.as_ref(),
                operator,
                replace_command(5, Some(4), "revoked")
            )
            .await
            .is_err()
        );
        let member_context = authorize_organization_member(
            actor(3),
            alpha,
            first
                .membership_authorization(actor(3), alpha)
                .await
                .unwrap(),
        )
        .unwrap();
        let mut tx = crate::context::begin_member(first.test_pool(), member_context)
            .await
            .unwrap();
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM linex.project_settings_revisions")
                .fetch_one(&mut *tx)
                .await
                .unwrap();
        assert_eq!(count, 0);
        tx.rollback().await.unwrap();
    }
    let scoped = authorize_platform_administrator(
        actor(0),
        &identities[0],
        &BTreeSet::from([35001]),
        PlatformScope::Organization(alpha),
    )
    .unwrap();
    let reason = AdministrativeReason::new("Settings support inspection").unwrap();
    assert_eq!(
        PlatformProjectSettingsRepository::current_as_admin(
            first.as_ref(),
            scoped,
            reason.clone(),
            project.id
        )
        .await
        .unwrap()
        .head,
        Some(r4.clone())
    );
    assert!(
        PlatformProjectSettingsRepository::current_as_admin(
            first.as_ref(),
            admin,
            reason.clone(),
            project.id
        )
        .await
        .is_err()
    );
    let wrong_scope = authorize_platform_administrator(
        actor(0),
        &identities[0],
        &BTreeSet::from([35001]),
        PlatformScope::Organization(beta),
    )
    .unwrap();
    assert!(
        PlatformProjectSettingsRepository::current_as_admin(
            first.as_ref(),
            wrong_scope,
            reason.clone(),
            project.id
        )
        .await
        .is_err()
    );
    let deleted = ProjectRepository::delete(
        first.as_ref(),
        owner,
        project.id,
        TransitionProjectCommand {
            expected: r4.project_revision,
            transition: ProjectTransition::Delete,
            typed_name: Some("Settings project".into()),
        },
    )
    .await
    .unwrap();
    assert!(
        ProjectSettingsRepository::current(second.as_ref(), grant)
            .await
            .is_err()
    );
    assert!(
        ProjectSettingsRepository::history(second.as_ref(), grant, None, 25)
            .await
            .is_err()
    );
    assert!(
        ProjectSettingsRepository::replace(
            second.as_ref(),
            grant,
            replace_command(deleted.revision.get(), Some(4), "deleted")
        )
        .await
        .is_err()
    );
    let restored = ProjectRepository::restore(first.as_ref(), owner, project.id, deleted.revision)
        .await
        .unwrap();
    let recovered = ProjectSettingsRepository::current(first.as_ref(), grant)
        .await
        .unwrap();
    assert_eq!(recovered.head, Some(r4.clone()));
    let mut generation_tx = crate::context::begin_member(first.test_pool(), owner.member())
        .await
        .unwrap();
    let generation: i64 =
        sqlx::query_scalar("SELECT grant_generation FROM linex.projects WHERE id=$1")
            .bind(project.id.as_uuid())
            .fetch_one(&mut *generation_tx)
            .await
            .unwrap();
    generation_tx.commit().await.unwrap();
    assert_eq!(generation, 2);
    assert_eq!(r4.grant_generation.get(), 1);
    assert_eq!(recovered.head.as_ref().unwrap().requested.secrets.len(), 0);
    let fence = linex_application::projects::ProjectLifecycleBarrier {
        revision: restored.revision,
        grant_generation: Revision::new(generation).unwrap(),
        cancellation: linex_domain::ProjectCancellation::All,
        recorded_at: r4.created_at,
    };
    assert!(!fence.grant_is_current(r4.grant_generation));
    assert!(
        !ProjectRepository::configuration(first.as_ref(), grant)
            .await
            .unwrap()
            .blockers
            .contains(&ProjectReadinessBlocker::SecretValidationPending)
    );
    assert_eq!(recovered.project_revision, restored.revision);
    assert_eq!(
        ProjectSettingsRepository::history(first.as_ref(), grant, None, 25)
            .await
            .unwrap()
            .items
            .len(),
        4
    );
    assert_eq!(first.readiness().await, ReadinessState::Ready);
    mapping_snapshots(&first, owner, actor(1), &migration_url).await;
    query_plans(&first, owner, project.id, &migration_url).await;
    let single = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(1).unwrap(),
    )
    .unwrap()
    .with_project_settings(SettingsDefaults::v1(1, 7200), syntax.clone());
    assert!(
        ProjectSettingsRepository::current(&single, grant)
            .await
            .is_ok()
    );
    let clean:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM linex.project_settings_revisions),(SELECT count(*) FROM linex.project_settings_heads)").fetch_one(single.test_pool()).await.unwrap();
    assert_eq!(clean, (0, 0));
    let mut invalid = replace_command(restored.revision.get(), Some(4), "pool rollback");
    invalid.requested.validation.body = "invalid syntax fixture".into();
    assert!(
        ProjectSettingsRepository::replace(&single, grant, invalid)
            .await
            .is_err()
    );
    let clean:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM linex.project_settings_revisions),(SELECT count(*) FROM linex.project_settings_heads)").fetch_one(single.test_pool()).await.unwrap();
    assert_eq!(clean, (0, 0));
    single.close().await;
    let admin_project =
        ProjectRepository::create(first.as_ref(), owner, command("Scoped settings write", 8))
            .await
            .unwrap()
            .project;
    let admin_revision = PlatformProjectSettingsRepository::replace_as_admin(
        first.as_ref(),
        scoped,
        reason,
        admin_project.id,
        replace_command(1, None, "scoped admin"),
    )
    .await
    .unwrap();
    assert_eq!(admin_revision.author, identities[0].user_id);
    let admin_project_grant =
        authorize_project::<ConfigureProjectSettings>(first.as_ref(), actor(1), admin_project.id)
            .await
            .unwrap();
    assert_eq!(
        ProjectSettingsRepository::current(first.as_ref(), admin_project_grant)
            .await
            .unwrap()
            .head,
        Some(admin_revision)
    );
    let replacement = first
        .add_membership_as_owner(
            owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("s-admin@example.invalid").unwrap(),
                role: OrganizationRole::Owner,
                idempotency: test_idempotency(7),
            },
        )
        .await
        .unwrap()
        .membership;
    let new_owner = project_owner(&first, actor(0), alpha).await;
    assert_eq!(new_owner.membership_id(), replacement.id);
    first
        .remove_membership_as_owner(new_owner, owner.membership_id(), Revision::new(1).unwrap())
        .await
        .unwrap();
    assert!(
        ProjectSettingsRepository::current(first.as_ref(), grant)
            .await
            .is_err()
    );
    assert!(
        ProjectSettingsRepository::history(first.as_ref(), grant, None, 25)
            .await
            .is_err()
    );
    assert!(
        ProjectSettingsRepository::replace(
            first.as_ref(),
            grant,
            replace_command(restored.revision.get(), Some(4), "revoked owner")
        )
        .await
        .is_err()
    );
    first.close().await;
    second.close().await;
}

async fn mapping_snapshots(
    p: &PostgresPersistence,
    owner: OrganizationOwnerContext,
    actor: AuthenticatedUserContext,
    migration: &str,
) {
    let selected = super::mapping_contract::provider_rows(migration, owner, 51).await;
    let project = ProjectRepository::create(p, owner, command("Mapping settings history", 6))
        .await
        .unwrap()
        .project;
    let grant = authorize_project::<ConfigureProjectSettings>(p, actor, project.id)
        .await
        .unwrap();
    let mut requested = replace_command(1, None, "immutable mapping input");
    requested.requested.in_progress_state = Some("in-progress".into());
    requested.requested.done_state = Some("done".into());
    let initial = ProjectSettingsRepository::replace(p, grant, requested)
        .await
        .unwrap();
    assert!(initial.mappings.is_none());
    assert!(initial.effective.target_branch.is_none());
    let mapped = ProjectRepository::edit(
        p,
        grant,
        EditProjectCommand {
            expected: initial.project_revision,
            name: project.name.clone(),
            mappings: Some(selected.clone()),
        },
    )
    .await
    .unwrap();
    let snapshot = ProjectSettingsRepository::current(p, grant)
        .await
        .unwrap()
        .head
        .unwrap();
    assert_eq!(snapshot.project_revision, mapped.project.revision);
    assert_eq!(snapshot.number.get(), 2);
    assert_eq!(snapshot.mappings, Some(selected.clone()));
    assert_eq!(snapshot.effective.target_branch.as_deref(), Some("main"));
    let blockers = ProjectRepository::configuration(p, grant)
        .await
        .unwrap()
        .blockers;
    assert!(!blockers.contains(&ProjectReadinessBlocker::SettingsValidationPending));
    for pending in [
        ProjectReadinessBlocker::PlaneSetupPending,
        ProjectReadinessBlocker::CodexCredentialPending,
        ProjectReadinessBlocker::MachineSelectionPending,
    ] {
        assert!(blockers.contains(&pending));
    }
    let mut remapped = selected;
    remapped.plane_project_id = "10000000-0000-4000-8000-000000000002".into();
    ProjectRepository::edit(
        p,
        grant,
        EditProjectCommand {
            expected: snapshot.project_revision,
            name: project.name,
            mappings: Some(remapped.clone()),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        ProjectSettingsRepository::replace(
            p,
            grant,
            replace_command(
                snapshot.project_revision.get(),
                Some(2),
                "stale mapping bypass"
            )
        )
        .await,
        Err(SettingsFailure::Project(ProjectFailure::Policy(
            ProjectPolicyError::RevisionConflict
        )))
    );
    let latest = ProjectSettingsRepository::current(p, grant)
        .await
        .unwrap()
        .head
        .unwrap();
    assert_eq!(latest.number.get(), 3);
    assert_eq!(latest.mappings, Some(remapped));
    let history = ProjectSettingsRepository::history(p, grant, Some(latest.number), 25)
        .await
        .unwrap();
    assert_eq!(history.items, vec![snapshot, initial]);
    enabled_candidate_rejected(p, grant, project.id, latest, migration).await;
}

async fn enabled_candidate_rejected(
    p: &PostgresPersistence,
    grant: AuthorizationGrant<ConfigureProjectSettings>,
    project: ProjectId,
    latest: linex_application::project_settings::SettingsRevision,
    migration: &str,
) {
    // Synthetic enabled lifecycle isolates the write guard. Production still
    // has unavailable later prerequisites, so it cannot enable this project.
    super::mapping_contract::enable(
        p,
        grant.tenant_context(),
        project,
        Arc::new(tokio::sync::Barrier::new(1)),
    )
    .await
    .unwrap();
    let before = audit_snapshot(migration, project).await;
    assert_eq!(
        ProjectSettingsRepository::replace(
            p,
            grant,
            replace_command(
                latest.project_revision.get(),
                Some(3),
                "blocked enabled candidate"
            )
        )
        .await,
        Err(SettingsFailure::Project(ProjectFailure::Policy(
            ProjectPolicyError::NotReady
        )))
    );
    assert_eq!(
        ProjectSettingsRepository::current(p, grant)
            .await
            .unwrap()
            .head,
        Some(latest.clone())
    );
    assert_eq!(audit_snapshot(migration, project).await, before);
    ProjectRepository::transition(
        p,
        grant,
        TransitionProjectCommand {
            expected: latest.project_revision,
            transition: ProjectTransition::Disable,
            typed_name: None,
        },
    )
    .await
    .unwrap();
}

async fn query_plans(
    p: &PostgresPersistence,
    owner: OrganizationOwnerContext,
    project: ProjectId,
    migration: &str,
) {
    let mut c = migration_connection(migration).await;
    let mut fixture = c.begin().await.unwrap();
    fixture
        .execute("ALTER TABLE linex.project_settings_revisions DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("INSERT INTO linex.project_settings_revisions(id,organization_id,project_id,number,project_revision,grant_generation,author_user_id,created_at,requested,defaults,effective,mappings) SELECT uuidv7(),organization_id,project_id,100+n,100+n,grant_generation,author_user_id,created_at,requested,defaults,effective,mappings FROM linex.project_settings_revisions CROSS JOIN generate_series(1,3000) n WHERE project_id=$1 AND number=1")
        .bind(project.as_uuid()).execute(&mut *fixture).await.unwrap();
    fixture.execute("ANALYZE linex.project_settings_revisions; ALTER TABLE linex.project_settings_revisions ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.project_settings_revisions FORCE ROW LEVEL SECURITY").await.unwrap();
    fixture.commit().await.unwrap();
    let mut tx = crate::context::begin_member(p.test_pool(), owner.member())
        .await
        .unwrap();
    let mut builder = sqlx::QueryBuilder::<sqlx::Postgres>::new("EXPLAIN (COSTS OFF) ");
    builder.push(crate::projects::settings::SETTINGS_HISTORY_QUERY);
    let plan: Vec<String> = builder
        .build_query_scalar()
        .bind(owner.organization_id().as_uuid())
        .bind(project.as_uuid())
        .bind(Some(2000_i64))
        .bind(26_i32)
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    let plan = plan.join("\n");
    assert!(
        plan.contains("project_settings_revisions_organization_id_project_id_numbe_key"),
        "history must use its scoped keyset index"
    );
    assert!(
        !plan.contains("Sort Key: project_settings_revisions.number"),
        "history must use native bounded ordering"
    );
    tx.rollback().await.unwrap();
}
