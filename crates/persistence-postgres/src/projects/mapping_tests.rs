//! Synthetic persisted discovery fixtures exercise the real project/RLS adapter.
use super::*;
use linex_application::projects::{ProjectChoiceKind, ProjectChoicePosition, ProjectMappings};
use linex_domain::{ConnectionOperationId, CredentialVersionId, ProviderConnectionId};

pub(super) async fn provider_rows(
    migration: &str,
    owner: OrganizationOwnerContext,
    offset: i64,
) -> ProjectMappings {
    let mut connection = migration_connection(migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.plane_connections DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.plane_credential_versions DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.plane_connection_operations DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.plane_discovered_projects DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.github_connections DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.github_connection_operations DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.github_repositories DISABLE ROW LEVEL SECURITY;").await.unwrap();
    let plane = ProviderConnectionId::generate();
    let version = CredentialVersionId::generate();
    let discovery = ConnectionOperationId::generate();
    tx.execute("ALTER TABLE linex.credential_key_references DISABLE ROW LEVEL SECURITY;
        INSERT INTO linex.credential_key_references(key_version) VALUES ('test-key-v1') ON CONFLICT DO NOTHING;
        ALTER TABLE linex.credential_key_references ENABLE ROW LEVEL SECURITY;")
        .await.unwrap();
    sqlx::query("INSERT INTO linex.plane_connections(id,organization_id,display_name,workspace_slug,revision,current_version_id,check_sequence,created_at) VALUES ($1,$2,'Duplicate connection','team',1,$3,1,clock_timestamp())")
        .bind(plane.as_uuid()).bind(owner.organization_id().as_uuid()).bind(version.as_uuid()).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.plane_credential_versions(id,organization_id,connection_id,credential_type,algorithm,key_version,nonce,ciphertext,created_at) VALUES ($1,$2,$3,'ticket_api_key','AES-256-GCM','test-key-v1',$4,$5,clock_timestamp())")
        .bind(version.as_uuid()).bind(owner.organization_id().as_uuid()).bind(plane.as_uuid()).bind(vec![u8::try_from(offset).unwrap();12]).bind(vec![0xA1_u8; 48]).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.plane_connection_operations(id,organization_id,connection_id,credential_version_id,connection_revision,sequence,actor_user_id,administrative,kind,workspace_slug,state,fence,attempts,health,complete,created_at,finished_at) VALUES ($1,$2,$3,$4,1,1,$5,false,'discover','team','succeeded',1,1,'healthy',true,transaction_timestamp(),clock_timestamp())")
        .bind(discovery.as_uuid()).bind(owner.organization_id().as_uuid()).bind(plane.as_uuid()).bind(version.as_uuid()).bind(owner.user_id().as_uuid()).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.plane_discovered_projects(organization_id,connection_id,operation_id,external_id,display_name) SELECT $1,$2,$3,'10000000-0000-4000-8000-'||lpad(n::text,12,'0'),'Duplicate Plane project' FROM generate_series(1,1000) n")
        .bind(owner.organization_id().as_uuid()).bind(plane.as_uuid()).bind(discovery.as_uuid()).execute(&mut *tx).await.unwrap();
    let git = ProviderConnectionId::generate();
    let verified = ConnectionOperationId::generate();
    let material = CredentialVersionId::generate();
    sqlx::query("INSERT INTO linex.github_connections(id,organization_id,app_id,installation_id,display_name,account_id,account_name,state,revision,generation,check_sequence,created_at,verified_at) VALUES ($1,$2,34000,$3,'Duplicate connection',34000,'example','active',1,1,1,transaction_timestamp(),clock_timestamp())")
        .bind(git.as_uuid()).bind(owner.organization_id().as_uuid()).bind(34000+offset).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.github_connection_operations(id,organization_id,connection_id,kind,connection_revision,connection_generation,sequence,actor_user_id,github_user_id,administrative,state,health,fence,attempts,created_at,expires_at,finished_at,material_id,state_hash,browser_binding_hash) VALUES ($1,$2,$3,'authorize',1,1,1,$4,34004,false,'succeeded','unchecked',1,1,transaction_timestamp(),transaction_timestamp()+interval '10 minutes',clock_timestamp(),$5,$6,$7)")
        .bind(verified.as_uuid()).bind(owner.organization_id().as_uuid()).bind(git.as_uuid()).bind(owner.user_id().as_uuid()).bind(material.as_uuid()).bind(vec![0xB1_u8; 32]).bind(vec![0xB2_u8; 32]).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO linex.github_repositories(organization_id,connection_id,external_id,display_name,default_branch,archived,disabled,health,verified_operation_id) SELECT $1,$2,9007199254740992+n,'example/duplicate','main',false,false,'unchecked',$3 FROM generate_series(1,1000) n")
        .bind(owner.organization_id().as_uuid()).bind(git.as_uuid()).bind(verified.as_uuid()).execute(&mut *tx).await.unwrap();
    tx.execute("SET CONSTRAINTS ALL IMMEDIATE; ALTER TABLE linex.plane_connections ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.plane_connections FORCE ROW LEVEL SECURITY; ALTER TABLE linex.plane_credential_versions ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.plane_credential_versions FORCE ROW LEVEL SECURITY; ALTER TABLE linex.plane_connection_operations ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.plane_connection_operations FORCE ROW LEVEL SECURITY; ALTER TABLE linex.plane_discovered_projects ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.plane_discovered_projects FORCE ROW LEVEL SECURITY; ALTER TABLE linex.github_connections ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.github_connections FORCE ROW LEVEL SECURITY; ALTER TABLE linex.github_connection_operations ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.github_connection_operations FORCE ROW LEVEL SECURITY; ALTER TABLE linex.github_repositories ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.github_repositories FORCE ROW LEVEL SECURITY;").await.unwrap();
    tx.commit().await.unwrap();
    ProjectMappings {
        plane_connection_id: plane,
        plane_discovery_id: discovery,
        plane_workspace: "team".into(),
        plane_project_id: "10000000-0000-4000-8000-000000000001".into(),
        github_connection_id: git,
        github_repository_id: 9_007_199_254_740_993,
    }
}

pub(super) async fn enable(
    p: &PostgresPersistence,
    context: linex_application::TenantContext,
    project: ProjectId,
    barrier: Arc<tokio::sync::Barrier>,
) -> Result<(), sqlx::Error> {
    let mut tx = crate::context::begin_active_tenant(&p.pool, context)
        .await
        .unwrap();
    sqlx::query("UPDATE linex.projects SET lifecycle_state='enabled' WHERE id=$1")
        .bind(project.as_uuid())
        .execute(&mut *tx)
        .await?;
    barrier.wait().await;
    sqlx::query(
        "UPDATE linex.project_provider_mappings SET lifecycle_state='enabled' WHERE project_id=$1",
    )
    .bind(project.as_uuid())
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "one fixture relates mapping authorization, constrained identity and concurrent uniqueness"
)]
pub(super) async fn run(
    first: &PostgresPersistence,
    second: &PostgresPersistence,
    owner: OrganizationOwnerContext,
    owner_user: AuthenticatedUserContext,
    operator_user: AuthenticatedUserContext,
    operator_membership: MembershipId,
    other: OrganizationOwnerContext,
    migration: &str,
) {
    let selected = provider_rows(migration, owner, 41).await;
    let foreign = provider_rows(migration, other, 42).await;
    query_plans(first, owner, other, &selected, migration).await;
    let unconfigured = ProjectRepository::create(first, owner, command("Unconfigured", 53))
        .await
        .unwrap()
        .project;
    let mut invalid = crate::context::begin_member(&first.pool, owner.member())
        .await
        .unwrap();
    sqlx::query("UPDATE linex.projects SET lifecycle_state='enabled' WHERE id=$1")
        .bind(unconfigured.id.as_uuid())
        .execute(&mut *invalid)
        .await
        .unwrap();
    let missing = invalid.commit().await.unwrap_err();
    assert_eq!(
        missing.as_database_error().unwrap().constraint(),
        Some("projects_enabled_mapping_fk")
    );
    let mut invalid = crate::context::begin_member(&first.pool, owner.member())
        .await
        .unwrap();
    let partial = sqlx::query("UPDATE linex.projects SET deleted_at=clock_timestamp() WHERE id=$1")
        .bind(unconfigured.id.as_uuid())
        .execute(&mut *invalid)
        .await
        .unwrap_err();
    assert_eq!(
        partial.as_database_error().unwrap().constraint(),
        Some("projects_recovery_consistent")
    );
    invalid.rollback().await.unwrap();
    let mut projects = Vec::new();
    for key in [51, 52] {
        projects.push(
            ProjectRepository::create(first, owner, command("Shared repository project", key))
                .await
                .unwrap()
                .project,
        );
    }
    for (index, project) in projects.iter().enumerate() {
        let grant = authorize_project::<ConfigureProjectSettings>(first, owner_user, project.id)
            .await
            .unwrap();
        let config = ProjectRepository::edit(
            first,
            grant,
            EditProjectCommand {
                expected: project.revision,
                name: project.name.clone(),
                mappings: Some(selected.clone()),
            },
        )
        .await
        .unwrap();
        assert_eq!(config.mappings, Some(selected.clone()));
        assert!(
            config
                .blockers
                .contains(&ProjectReadinessBlocker::GitHubSelectionUnavailable)
        );
        assert_eq!(
            ProjectRepository::edit(
                first,
                grant,
                EditProjectCommand {
                    expected: config.project.revision,
                    name: project.name.clone(),
                    mappings: Some(foreign.clone())
                }
            )
            .await
            .unwrap_err(),
            ProjectFailure::Tenancy(TenancyFailure::NotFound)
        );
        let role = authorize_project::<ManageProjectRoleAssignments>(first, owner_user, project.id)
            .await
            .unwrap();
        first
            .add_project_role(
                role,
                None,
                AddProjectRoleCommand {
                    assignment_id: ProjectRoleAssignmentId::generate(),
                    membership_id: operator_membership,
                    role: ProjectRole::Operator,
                    idempotency: test_idempotency(60 + u8::try_from(index).unwrap()),
                },
            )
            .await
            .unwrap();
    }
    let grant = authorize_project::<ConfigureProjectSettings>(first, operator_user, projects[0].id)
        .await
        .unwrap();
    let choices = ProjectRepository::choices(first, grant, ProjectChoiceKind::Plane, None, 1)
        .await
        .unwrap();
    assert_eq!(choices.items.len(), 1);
    assert!(choices.has_more);
    assert_eq!(choices.items[0].connection_id, selected.plane_connection_id);
    let after = ProjectChoicePosition {
        connection_id: choices.items[0].connection_id,
        external_id: choices.items[0].external_id.clone(),
    };
    let next = ProjectRepository::choices(second, grant, ProjectChoiceKind::Plane, Some(after), 1)
        .await
        .unwrap();
    assert_eq!(
        next.items[0].external_id,
        "10000000-0000-4000-8000-000000000002"
    );
    let github = ProjectRepository::choices(first, grant, ProjectChoiceKind::GitHub, None, 1)
        .await
        .unwrap();
    assert_eq!(github.items[0].external_id, "9007199254740993");
    assert!(github.has_more);
    let mut direct = crate::context::begin_active_tenant(&first.pool, grant.tenant_context())
        .await
        .unwrap();
    sqlx::query("SELECT set_config('linex.project_configuration_id',$1,true)")
        .bind(projects[0].id.to_string())
        .execute(&mut *direct)
        .await
        .unwrap();
    let keys: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.plane_credential_versions")
        .fetch_one(&mut *direct)
        .await
        .unwrap();
    assert_eq!(keys, 0);
    let foreign_visible: i64 =
        sqlx::query_scalar("SELECT count(*) FROM linex.plane_connections WHERE id=$1")
            .bind(foreign.plane_connection_id.as_uuid())
            .fetch_one(&mut *direct)
            .await
            .unwrap();
    assert_eq!(foreign_visible, 0);
    let cross = sqlx::query(
        "UPDATE linex.project_provider_mappings SET github_connection_id=$2 WHERE project_id=$1",
    )
    .bind(projects[0].id.as_uuid())
    .bind(foreign.github_connection_id.as_uuid())
    .execute(&mut *direct)
    .await
    .unwrap_err();
    assert_eq!(
        cross.as_database_error().unwrap().code().as_deref(),
        Some("23503")
    );
    direct.rollback().await.unwrap();
    // These direct runtime transactions isolate the declarative unique index;
    // production enablement remains blocked by real unimplemented prerequisites.
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let owner_grant =
        authorize_project::<ConfigureProjectSettings>(first, owner_user, projects[0].id)
            .await
            .unwrap();
    let operator_grant =
        authorize_project::<ConfigureProjectSettings>(second, operator_user, projects[1].id)
            .await
            .unwrap();
    let outcomes = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(
            enable(
                first,
                owner_grant.tenant_context(),
                projects[0].id,
                barrier.clone()
            ),
            enable(
                second,
                operator_grant.tenant_context(),
                projects[1].id,
                barrier
            )
        )
    })
    .await
    .unwrap();
    assert_ne!(outcomes.0.is_ok(), outcomes.1.is_ok());
    let loser = outcomes.0.err().or_else(|| outcomes.1.err()).unwrap();
    assert_eq!(
        loser.as_database_error().unwrap().constraint(),
        Some("project_provider_mappings_enabled_plane")
    );
    let mut tx = crate::context::begin_member(&first.pool, owner.member())
        .await
        .unwrap();
    let states: Vec<String> = sqlx::query_scalar(
        "SELECT lifecycle_state FROM linex.projects WHERE id=ANY($1) ORDER BY lifecycle_state",
    )
    .bind(projects.iter().map(|p| p.id.as_uuid()).collect::<Vec<_>>())
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert_eq!(states, vec!["draft", "enabled"]);
    let shared:i64=sqlx::query_scalar("SELECT count(*) FROM linex.project_provider_mappings WHERE github_connection_id=$1 AND github_repository_id=$2").bind(selected.github_connection_id.as_uuid()).bind(selected.github_repository_id).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(shared, 2);
    tx.rollback().await.unwrap();
    // A later complete empty snapshot invalidates prior Plane discovery for new selection.
    let mut offline = migration_connection(migration).await;
    let mut snapshot = offline.begin().await.unwrap();
    snapshot.execute("ALTER TABLE linex.plane_connection_operations DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.plane_connections DISABLE ROW LEVEL SECURITY").await.unwrap();
    sqlx::query("INSERT INTO linex.plane_connection_operations(id,organization_id,connection_id,credential_version_id,connection_revision,sequence,actor_user_id,administrative,kind,workspace_slug,state,fence,attempts,health,complete,created_at,finished_at) SELECT $1,organization_id,connection_id,credential_version_id,connection_revision,2,actor_user_id,administrative,kind,workspace_slug,state,fence,attempts,health,complete,clock_timestamp(),clock_timestamp() FROM linex.plane_connection_operations WHERE id=$2").bind(ConnectionOperationId::generate().as_uuid()).bind(selected.plane_discovery_id.as_uuid()).execute(&mut *snapshot).await.unwrap();
    sqlx::query("UPDATE linex.plane_connections SET check_sequence=2 WHERE id=$1")
        .bind(selected.plane_connection_id.as_uuid())
        .execute(&mut *snapshot)
        .await
        .unwrap();
    snapshot.execute("SET CONSTRAINTS ALL IMMEDIATE; ALTER TABLE linex.plane_connection_operations ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.plane_connections ENABLE ROW LEVEL SECURITY").await.unwrap();
    snapshot.commit().await.unwrap();
    let current = ProjectRepository::configuration(first, grant)
        .await
        .unwrap();
    assert!(
        current
            .blockers
            .contains(&ProjectReadinessBlocker::PlaneSelectionUnavailable)
    );
    assert!(
        ProjectRepository::choices(first, grant, ProjectChoiceKind::Plane, None, 25)
            .await
            .unwrap()
            .items
            .is_empty()
    );
    // An unchanged unavailable selection still permits safe display-name edits.
    let retained = ProjectRepository::edit(
        first,
        grant,
        EditProjectCommand {
            expected: current.project.revision,
            name: ProjectName::new("Retained selection").unwrap(),
            mappings: Some(selected),
        },
    )
    .await
    .unwrap();
    let deleted = ProjectRepository::delete(
        first,
        owner,
        projects[0].id,
        TransitionProjectCommand {
            expected: retained.project.revision,
            transition: ProjectTransition::Delete,
            typed_name: Some("Retained selection".into()),
        },
    )
    .await
    .unwrap();
    let mut ordinary = crate::context::begin_member(&first.pool, owner.member())
        .await
        .unwrap();
    let hidden:(i64,i64)=sqlx::query_as("SELECT (SELECT count(*) FROM linex.project_provider_mappings WHERE project_id=$1),(SELECT count(*) FROM linex.project_role_assignments WHERE project_id=$1)").bind(projects[0].id.as_uuid()).fetch_one(&mut *ordinary).await.unwrap();
    assert_eq!(hidden, (0, 0));
    let shared_connection: i64 =
        sqlx::query_scalar("SELECT count(*) FROM linex.github_connections WHERE id=$1")
            .bind(
                retained
                    .mappings
                    .as_ref()
                    .unwrap()
                    .github_connection_id
                    .as_uuid(),
            )
            .fetch_one(&mut *ordinary)
            .await
            .unwrap();
    assert_eq!(shared_connection, 1);
    ordinary.rollback().await.unwrap();
    let restored = ProjectRepository::restore(second, owner, projects[0].id, deleted.revision)
        .await
        .unwrap();
    assert_eq!(restored.lifecycle, ProjectLifecycle::Disabled);
    assert_eq!(
        ProjectRepository::configuration(first, grant)
            .await
            .unwrap()
            .mappings,
        retained.mappings
    );
}

async fn query_plans(
    first: &PostgresPersistence,
    owner: OrganizationOwnerContext,
    other: OrganizationOwnerContext,
    selected: &ProjectMappings,
    migration: &str,
) {
    let mut connection = migration_connection(migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.organizations DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.organization_memberships DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.projects DISABLE ROW LEVEL SECURITY").await.unwrap();
    sqlx::query("WITH new_organizations AS (INSERT INTO linex.organizations(id,created_at,display_name,lifecycle_state,revision,updated_at,created_by_user_id,authorization_generation) SELECT uuidv7(),transaction_timestamp(),'Plan tenant','active',1,transaction_timestamp(),$1,1 FROM generate_series(1,100) RETURNING id), memberships AS (INSERT INTO linex.organization_memberships(id,organization_id,user_id,role,revision,created_at,updated_at) SELECT uuidv7(),id,$1,'owner',1,transaction_timestamp(),transaction_timestamp() FROM new_organizations) INSERT INTO linex.projects(id,organization_id,created_by_user_id,created_at,display_name,lifecycle_state,revision,updated_at,grant_generation) SELECT uuidv7(),o.id,$1,transaction_timestamp(),'Plan project','draft',1,transaction_timestamp(),1 FROM new_organizations o CROSS JOIN generate_series(1,10)")
        .bind(other.user_id().as_uuid()).execute(&mut *tx).await.unwrap();
    tx.execute("SET CONSTRAINTS ALL IMMEDIATE; ALTER TABLE linex.organizations ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.organization_memberships ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.projects ENABLE ROW LEVEL SECURITY; ANALYZE linex.projects; ANALYZE linex.plane_connections; ANALYZE linex.plane_connection_operations; ANALYZE linex.plane_discovered_projects; ANALYZE linex.github_connections; ANALYZE linex.github_repositories").await.unwrap();
    tx.commit().await.unwrap();
    let mut tx = crate::context::begin_member(&first.pool, owner.member())
        .await
        .unwrap();
    let mut builder = sqlx::QueryBuilder::<sqlx::Postgres>::new("EXPLAIN (COSTS OFF) ");
    builder.push(crate::projects::PROJECT_PAGE_QUERY);
    let page: Vec<String> = builder
        .build_query_scalar()
        .bind(owner.organization_id().as_uuid())
        .bind(None::<uuid::Uuid>)
        .bind(26_i32)
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    let page = page.join("\n");
    assert!(
        page.contains("projects_active_page"),
        "{}",
        plan_outline(&page)
    );
    assert!(
        page.contains("organization_id ="),
        "{}",
        plan_outline(&page)
    );
    let mut builder = sqlx::QueryBuilder::<sqlx::Postgres>::new("EXPLAIN (COSTS OFF) ");
    builder.push(crate::projects::choices::PLANE_CHOICES_QUERY);
    let plane: Vec<String> = builder
        .build_query_scalar()
        .bind(owner.organization_id().as_uuid())
        .bind(Some(selected.plane_connection_id.as_uuid()))
        .bind(Some("10000000-0000-4000-8000-000000000001"))
        .bind(26_i32)
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    let plane = plane.join("\n");
    assert!(
        plane.contains("plane_discovered_projects_pkey"),
        "{}",
        plan_outline(&plane)
    );
    assert!(plane.contains("operation_id"), "{}", plan_outline(&plane));
    let mut builder = sqlx::QueryBuilder::<sqlx::Postgres>::new("EXPLAIN (COSTS OFF) ");
    builder.push(crate::projects::choices::GITHUB_CHOICES_QUERY);
    let git: Vec<String> = builder
        .build_query_scalar()
        .bind(owner.organization_id().as_uuid())
        .bind(Some(selected.github_connection_id.as_uuid()))
        .bind(Some(9_007_199_254_740_993_i64))
        .bind(26_i32)
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    let git = git.join("\n");
    assert!(
        git.contains("github_repositories_pkey"),
        "{}",
        plan_outline(&git)
    );
    assert!(git.contains("connection_id"), "{}", plan_outline(&git));
    tx.rollback().await.unwrap();
}

fn plan_outline(plan: &str) -> String {
    plan.lines()
        .filter(|line| {
            line.contains("github_repositories")
                || line.contains("plane_discovered_projects")
                || line.contains("projects_active_page")
                || line.contains("Sort Key")
                || line.trim() == "Limit"
        })
        .take(18)
        .collect::<Vec<_>>()
        .join("\n")
}
