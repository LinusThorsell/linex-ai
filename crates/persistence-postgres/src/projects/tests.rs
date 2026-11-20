//! Real runtime-role project lifecycle qualification, serialized by the harness.
use super::*;
use linex_application::{
    ConfigureProjectSettings,
    projects::{
        CreateProjectCommand, EditProjectCommand, PlatformProjectRepository, ProjectFailure,
        ProjectReadinessBlocker, ProjectRepository, TransitionProjectCommand,
    },
};
use linex_domain::{ProjectLifecycle, ProjectName, ProjectPolicyError, ProjectTransition};
#[path = "mapping_tests.rs"]
mod mapping_contract;
#[path = "setup_tests.rs"]
mod setup_contract;

async fn project_owner(
    p: &PostgresPersistence,
    user: AuthenticatedUserContext,
    org: OrganizationId,
) -> OrganizationOwnerContext {
    authorize_organization_owner(
        authorize_organization_member(
            user,
            org,
            p.membership_authorization(user, org).await.unwrap(),
        )
        .unwrap(),
    )
    .unwrap()
}
fn command(name: &str, key: u8) -> CreateProjectCommand {
    CreateProjectCommand {
        name: ProjectName::new(name).unwrap(),
        idempotency: test_idempotency(key),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
#[allow(
    clippy::too_many_lines,
    reason = "one real tenant fixture qualifies atomic lifecycle and recovery"
)]
async fn postgres_m3_4_contract() {
    let runtime_url = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    let migration_url = required_test_url("LINEX_TEST_DATABASE_MIGRATION_URL");
    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
    let first = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(4).unwrap(),
    )
    .unwrap();
    let second = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(4).unwrap(),
    )
    .unwrap();
    let mut ids = Vec::new();
    for (id, name, email) in [
        (34001, "project-admin", "project-admin@example.invalid"),
        (34002, "project-owner", "project-owner@example.invalid"),
        (34003, "project-other", "project-other@example.invalid"),
        (34004, "project-member", "project-member@example.invalid"),
    ] {
        ids.push(
            first
                .resolve_and_refresh(provider_identity(id, name, Some((email, true))))
                .await
                .unwrap(),
        );
    }
    let actor = |i: usize| {
        AuthenticatedUserContext::from_authenticated_session(
            ids[i].user_id,
            CorrelationId::generate(),
        )
    };
    let admin = authorize_platform_administrator(
        actor(0),
        &ids[0],
        &BTreeSet::from([34001]),
        PlatformScope::Global,
    )
    .unwrap();
    let alpha = OrganizationId::generate();
    let beta = OrganizationId::generate();
    for (org, email, key) in [
        (alpha, "project-owner@example.invalid", 1),
        (beta, "project-other@example.invalid", 2),
    ] {
        first
            .create_organization(
                admin,
                CreateOrganizationCommand {
                    organization_id: org,
                    display_name: OrganizationName::new("Duplicate organization").unwrap(),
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
    let member = first
        .add_membership_as_owner(
            owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("project-member@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(3),
            },
        )
        .await
        .unwrap()
        .membership;
    // Separate replica pools race exact-key creation; only one durable identity.
    let (a, b) = tokio::join!(
        ProjectRepository::create(&first, owner, command(" Café ", 10)),
        ProjectRepository::create(&second, owner, command("Café", 10))
    );
    let a = a.unwrap();
    let b = b.unwrap();
    assert_eq!(a.project, b.project);
    assert_ne!(a.replayed, b.replayed);
    let project = a.project;
    expired_creation_key(&first, owner, &migration_url).await;
    let mut conflict = command("Changed", 10);
    conflict.idempotency.request_fingerprint = [99; 32];
    assert_eq!(
        ProjectRepository::create(&first, owner, conflict)
            .await
            .unwrap_err(),
        ProjectFailure::Tenancy(TenancyFailure::IdempotencyKeyReused)
    );
    let grant = authorize_project::<ConfigureProjectSettings>(&first, actor(1), project.id)
        .await
        .unwrap();
    let config = ProjectRepository::configuration(&first, grant)
        .await
        .unwrap();
    assert_eq!(config.project.lifecycle, ProjectLifecycle::Draft);
    assert!(
        config
            .blockers
            .contains(&ProjectReadinessBlocker::ProviderMappingsMissing)
    );
    assert!(
        config
            .blockers
            .contains(&ProjectReadinessBlocker::CodexCredentialPending)
    );
    assert_eq!(
        ProjectRepository::transition(
            &first,
            grant,
            TransitionProjectCommand {
                expected: project.revision,
                transition: ProjectTransition::Enable,
                typed_name: None
            }
        )
        .await
        .unwrap_err(),
        ProjectFailure::Policy(ProjectPolicyError::NotReady)
    );
    let role_grant =
        authorize_project::<ManageProjectRoleAssignments>(&first, actor(1), project.id)
            .await
            .unwrap();
    let assignment = first
        .add_project_role(
            role_grant,
            None,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: member.id,
                role: ProjectRole::Operator,
                idempotency: test_idempotency(11),
            },
        )
        .await
        .unwrap()
        .assignment;
    let operator = authorize_project::<ConfigureProjectSettings>(&second, actor(3), project.id)
        .await
        .unwrap();
    let edited = ProjectRepository::edit(
        &second,
        operator,
        EditProjectCommand {
            expected: project.revision,
            name: ProjectName::new("Project name").unwrap(),
            mappings: None,
        },
    )
    .await
    .unwrap()
    .project;
    assert_eq!(edited.revision.get(), 2);
    assert_eq!(
        ProjectRepository::edit(
            &first,
            grant,
            EditProjectCommand {
                expected: project.revision,
                name: ProjectName::new("Stale").unwrap(),
                mappings: None
            }
        )
        .await
        .unwrap_err(),
        ProjectFailure::Policy(ProjectPolicyError::RevisionConflict)
    );
    assert!(
        ProjectRepository::configuration(&second, operator)
            .await
            .is_ok()
    );
    assert_eq!(
        ProjectRepository::transition(
            &second,
            operator,
            TransitionProjectCommand {
                expected: edited.revision,
                transition: ProjectTransition::Delete,
                typed_name: Some("Project name".into())
            }
        )
        .await
        .unwrap_err(),
        ProjectFailure::Tenancy(TenancyFailure::Forbidden)
    );
    assert!(
        ProjectRepository::list(&first, other.member(), None, 25)
            .await
            .unwrap()
            .items
            .is_empty()
    );
    assert!(
        authorize_project::<ConfigureProjectSettings>(&first, actor(2), project.id)
            .await
            .is_err()
    );
    assert_eq!(
        ProjectRepository::recovery(&first, other, project.id)
            .await
            .unwrap_err(),
        ProjectFailure::Tenancy(TenancyFailure::NotFound)
    );
    let delete = |name: &str| TransitionProjectCommand {
        expected: edited.revision,
        transition: ProjectTransition::Delete,
        typed_name: Some(name.into()),
    };
    assert_eq!(
        ProjectRepository::delete(&first, owner, project.id, delete("project name"))
            .await
            .unwrap_err(),
        ProjectFailure::Policy(ProjectPolicyError::ConfirmationMismatch)
    );
    // A failing audit insert rolls back the project, generation and barriers.
    let mut offline = migration_connection(&migration_url).await;
    sqlx::query("ALTER TABLE linex.audit_events ADD CONSTRAINT project_test_reject_delete CHECK (action<>'project.delete') NOT VALID").execute(&mut offline).await.unwrap();
    assert!(
        ProjectRepository::delete(&first, owner, project.id, delete("Project name"))
            .await
            .is_err()
    );
    sqlx::query("ALTER TABLE linex.audit_events DROP CONSTRAINT project_test_reject_delete")
        .execute(&mut offline)
        .await
        .unwrap();
    assert_eq!(
        ProjectRepository::configuration(&first, grant)
            .await
            .unwrap()
            .project,
        edited
    );
    let deleted = ProjectRepository::delete(&first, owner, project.id, delete("Project name"))
        .await
        .unwrap();
    assert_eq!(
        deleted.recovery_deadline.unix_timestamp_micros()
            - deleted.deleted_at.unix_timestamp_micros(),
        i128::from(linex_domain::PROJECT_RECOVERY_MICROS)
    );
    assert!(
        ProjectRepository::list(&second, owner.member(), None, 25)
            .await
            .unwrap()
            .items
            .is_empty()
    );
    assert!(
        ProjectRepository::configuration(&first, grant)
            .await
            .is_err()
    );
    assert!(
        ProjectRepository::configuration(&second, operator)
            .await
            .is_err()
    );
    assert!(
        authorize_project::<ViewProjectOperationalStatus>(&second, actor(1), project.id)
            .await
            .is_err()
    );
    let mut direct = crate::context::begin_member(&first.pool, owner.member())
        .await
        .unwrap();
    let visible:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM linex.projects WHERE id=$1),(SELECT count(*) FROM linex.project_role_assignments WHERE project_id=$1)").bind(project.id.as_uuid()).fetch_one(&mut *direct).await.unwrap();
    assert_eq!(visible, (0, 0));
    sqlx::query("SELECT set_config('linex.project_recovery_id','malformed-recovery-id',true)")
        .execute(&mut *direct)
        .await
        .unwrap();
    let malformed: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.projects WHERE id=$1")
        .bind(project.id.as_uuid())
        .fetch_one(&mut *direct)
        .await
        .unwrap();
    assert_eq!(malformed, 0);
    direct.rollback().await.unwrap();
    assert_eq!(
        ProjectRepository::recovery(&second, owner, project.id)
            .await
            .unwrap(),
        deleted
    );
    // Membership promotion must revoke dormant assignments too, atomically.
    first
        .change_membership_as_owner(owner, member.id, member.revision, OrganizationRole::Owner)
        .await
        .unwrap();
    let new_owner = project_owner(&first, actor(3), alpha).await;
    let restored = ProjectRepository::restore(&second, new_owner, project.id, deleted.revision)
        .await
        .unwrap();
    assert_eq!(restored.lifecycle, ProjectLifecycle::Disabled);
    assert_eq!(restored.revision.get(), 4);
    let mut inspect = offline.begin().await.unwrap();
    inspect.execute("ALTER TABLE linex.project_lifecycle_records DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.audit_events DISABLE ROW LEVEL SECURITY").await.unwrap();
    let records:Vec<(i64,i64,String,bool)>=sqlx::query_as("SELECT revision,grant_generation,cancellation,revoke_grants FROM linex.project_lifecycle_records WHERE project_id=$1 ORDER BY revision").bind(project.id.as_uuid()).fetch_all(&mut *inspect).await.unwrap();
    assert_eq!(
        records,
        vec![(3, 2, "all".into(), true), (4, 2, "none".into(), false)]
    );
    let revoked:i64=sqlx::query_scalar("SELECT count(*) FROM linex.audit_events WHERE target_id=$1 AND action='project_role.implicit_revoke'").bind(assignment.id.as_uuid()).fetch_one(&mut *inspect).await.unwrap();
    assert_eq!(revoked, 1);
    inspect.rollback().await.unwrap();
    // Expiry uses database time, with the exact deadline excluded.
    let deleted_again = ProjectRepository::delete(
        &first,
        new_owner,
        project.id,
        TransitionProjectCommand {
            expected: restored.revision,
            transition: ProjectTransition::Delete,
            typed_name: Some("Project name".into()),
        },
    )
    .await
    .unwrap();
    let mut expire = offline.begin().await.unwrap();
    expire
        .execute("ALTER TABLE linex.projects DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("WITH t AS (SELECT clock_timestamp() AS observed) UPDATE linex.projects SET created_at=t.observed-interval '8 days',deleted_at=t.observed-interval '7 days',recovery_deadline=t.observed FROM t WHERE id=$1").bind(project.id.as_uuid()).execute(&mut *expire).await.unwrap();
    expire.execute("ALTER TABLE linex.projects ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.projects FORCE ROW LEVEL SECURITY").await.unwrap();
    expire.commit().await.unwrap();
    assert_eq!(
        ProjectRepository::restore(&first, new_owner, project.id, deleted_again.revision)
            .await
            .unwrap_err(),
        ProjectFailure::Policy(ProjectPolicyError::RecoveryExpired)
    );
    // A previously issued Owner context cannot survive an authority downgrade.
    let original = first
        .list_members(owner.member(), None, 100)
        .await
        .unwrap()
        .items
        .into_iter()
        .find(|m| m.user_id == ids[1].user_id)
        .unwrap();
    first
        .change_membership_as_owner(
            new_owner,
            original.id,
            original.revision,
            OrganizationRole::Member,
        )
        .await
        .unwrap();
    assert_eq!(
        ProjectRepository::recovery(&second, owner, project.id)
            .await
            .unwrap_err(),
        ProjectFailure::Tenancy(TenancyFailure::Forbidden)
    );
    mapping_contract::run(
        &first,
        &second,
        new_owner,
        actor(3),
        actor(1),
        original.id,
        other,
        &migration_url,
    )
    .await;
    // Audited recovery authority over a suspended organization never enables work.
    let suspended_project =
        ProjectRepository::create(&first, new_owner, command("Suspended recovery", 94))
            .await
            .unwrap()
            .project;
    let scoped_admin = authorize_platform_administrator(
        actor(0),
        &ids[0],
        &BTreeSet::from([34001]),
        PlatformScope::Organization(alpha),
    )
    .unwrap();
    let reason = AdministrativeReason::new("Qualify suspended project recovery").unwrap();
    let organization = first
        .get_admin_organization(scoped_admin, &reason)
        .await
        .unwrap();
    let suspended = first
        .transition_organization(
            scoped_admin,
            &reason,
            organization.revision,
            OrganizationState::Suspended,
        )
        .await
        .unwrap();
    assert_eq!(
        PlatformProjectRepository::transition_as_admin(
            &first,
            scoped_admin,
            reason.clone(),
            suspended_project.id,
            TransitionProjectCommand {
                expected: suspended_project.revision,
                transition: ProjectTransition::Enable,
                typed_name: None
            }
        )
        .await
        .unwrap_err(),
        ProjectFailure::Tenancy(TenancyFailure::OrganizationSuspended)
    );
    let deleted = PlatformProjectRepository::delete_as_admin(
        &first,
        scoped_admin,
        reason.clone(),
        suspended_project.id,
        TransitionProjectCommand {
            expected: suspended_project.revision,
            transition: ProjectTransition::Delete,
            typed_name: Some("Suspended recovery".into()),
        },
    )
    .await
    .unwrap();
    let restored = PlatformProjectRepository::restore_as_admin(
        &first,
        scoped_admin,
        reason.clone(),
        suspended_project.id,
        deleted.revision,
    )
    .await
    .unwrap();
    assert_eq!(restored.lifecycle, ProjectLifecycle::Disabled);
    first
        .transition_organization(
            scoped_admin,
            &reason,
            suspended.revision,
            OrganizationState::Active,
        )
        .await
        .unwrap();
    first.close().await;
    second.close().await;
}

async fn expired_creation_key(
    p: &PostgresPersistence,
    owner: OrganizationOwnerContext,
    migration: &str,
) {
    let previous = ProjectRepository::create(p, owner, command("Expiring key", 71))
        .await
        .unwrap()
        .project;
    let mut connection = migration_connection(migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.project_creation_idempotency DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("UPDATE linex.project_creation_idempotency SET expires_at=clock_timestamp()-interval '1 second' WHERE organization_id=$1 AND actor_user_id=$2 AND key_hash=$3").bind(owner.organization_id().as_uuid()).bind(owner.user_id().as_uuid()).bind(test_idempotency(71).key_hash.as_slice()).execute(&mut *tx).await.unwrap();
    // Exact replacement must not depend on draining this expired backlog.
    sqlx::query("INSERT INTO linex.project_creation_idempotency(organization_id,actor_user_id,administrative,key_hash,request_fingerprint,project_id,response_body,expires_at) SELECT organization_id,actor_user_id,administrative,decode(md5(n::text)||md5('backlog'||n::text),'hex'),request_fingerprint,project_id,response_body,expires_at FROM linex.project_creation_idempotency CROSS JOIN generate_series(1,1001) n WHERE organization_id=$1 AND actor_user_id=$2 AND key_hash=$3").bind(owner.organization_id().as_uuid()).bind(owner.user_id().as_uuid()).bind(test_idempotency(71).key_hash.as_slice()).execute(&mut *tx).await.unwrap();
    tx.execute("ALTER TABLE linex.project_creation_idempotency ENABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let mut command = command("Replacement after expiry", 71);
    command.idempotency.request_fingerprint = [72; 32];
    let replacement = ProjectRepository::create(p, owner, command).await.unwrap();
    assert!(!replacement.replayed);
    assert_ne!(replacement.project.id, previous.id);
    for project in [previous, replacement.project] {
        ProjectRepository::delete(
            p,
            owner,
            project.id,
            TransitionProjectCommand {
                expected: project.revision,
                transition: ProjectTransition::Delete,
                typed_name: Some(project.name.as_str().into()),
            },
        )
        .await
        .unwrap();
    }
}
#[path = "settings_tests.rs"]
mod settings_contract;

#[path = "../workflow/tests.rs"]
mod workflow_contract;
