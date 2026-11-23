//! Shared connection identity never grants another project's records or authority.
use super::*;

pub(super) async fn upgrade_existing(
    p: &PostgresPersistence,
    runtime: &str,
    migration: &str,
    grant: WorkGrant,
    mappings: &ProjectMappings,
    through: Option<i64>,
) {
    let id = DomainEventId::generate();
    let mut tx = crate::context::begin_active_tenant(&p.pool, grant.tenant_context())
        .await
        .unwrap();
    let before: time::OffsetDateTime = sqlx::query_scalar("INSERT INTO linex.task_deliveries(id,organization_id,project_id,provider,github_connection_id,provider_delivery_id,event_kind,source_version,body_sha256,received_at) VALUES($1,$2,$3,'github',$4,'before-schema-16','check_run',NULL,$5,clock_timestamp()) RETURNING received_at")
        .bind(id.as_uuid()).bind(grant.scope().organization_id().as_uuid()).bind(grant.scope().project_id().unwrap().as_uuid()).bind(mappings.github_connection_id.as_uuid()).bind([44_u8;32].as_slice()).fetch_one(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    if let Some(version) = through {
        let mut connection = migration_connection(migration).await;
        embedded_migrator()
            .run_to(version, &mut connection)
            .await
            .unwrap();
    } else {
        migrate(runtime, migration).await;
    }
    assert_eq!(
        WorkflowRepository::record_delivery(
            p,
            grant,
            DeliveryRecord {
                id: DomainEventId::generate(),
                provider: DeliveryProvider::GitHub,
                connection_id: mappings.github_connection_id,
                external_id: "before-schema-16".into(),
                event_kind: "check_run".into(),
                api_version: None,
                source_version: None,
                body_sha256: [44; 32],
            }
        )
        .await
        .unwrap(),
        id
    );
    let mut tx = crate::context::begin_active_tenant(&p.pool, grant.tenant_context())
        .await
        .unwrap();
    let after: time::OffsetDateTime =
        sqlx::query_scalar("SELECT received_at FROM linex.task_deliveries WHERE id=$1")
            .bind(id.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .unwrap();
    assert_eq!(after, before);
    tx.commit().await.unwrap();
}

#[allow(
    clippy::too_many_lines,
    reason = "one shared connection exercises routing, integrity and role isolation together"
)]
pub(super) async fn run(f: &Fixture) {
    let config =
        setup_contract::configured(&f.first, f.owner, f.user, f.mappings.clone(), 91).await;
    let project = config.scope().project_id().unwrap();
    let h = ProjectSettingsRepository::current(f.first.as_ref(), config)
        .await
        .unwrap()
        .head
        .unwrap();
    let identity = f
        .first
        .resolve_and_refresh(provider_identity(
            41005,
            "delivery-operator",
            Some(("delivery-dev@example.invalid", true)),
        ))
        .await
        .unwrap();
    let actor = AuthenticatedUserContext::from_authenticated_session(
        identity.user_id,
        CorrelationId::generate(),
    );
    let member = f
        .first
        .add_membership_as_owner(
            f.owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("delivery-dev@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(92),
            },
        )
        .await
        .unwrap()
        .membership;
    let roles =
        authorize_project::<ManageProjectRoleAssignments>(f.first.as_ref(), f.user, project)
            .await
            .unwrap();
    let assignment = f
        .first
        .add_project_role(
            roles,
            None,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: member.id,
                role: ProjectRole::Operator,
                idempotency: test_idempotency(93),
            },
        )
        .await
        .unwrap()
        .assignment;
    let operator = authorize_project::<StartTask>(f.first.as_ref(), actor, project)
        .await
        .unwrap();
    let original_project = f.grant.scope().project_id().unwrap();
    assert!(
        authorize_project::<StartTask>(f.first.as_ref(), actor, original_project)
            .await
            .is_err()
    );
    let delivery = DeliveryRecord {
        id: DomainEventId::generate(),
        provider: DeliveryProvider::GitHub,
        connection_id: f.mappings.github_connection_id,
        external_id: "shared-delivery".into(),
        event_kind: "check_run".into(),
        api_version: Some("synthetic-api-v1".into()),
        source_version: None,
        body_sha256: [31; 32],
    };
    let first = WorkflowRepository::record_delivery(f.first.as_ref(), f.grant, delivery.clone())
        .await
        .unwrap();
    let edits: [fn(&mut DeliveryRecord); 4] = [
        |r| r.event_kind = "check_suite".into(),
        |r| r.api_version = None,
        |r| r.source_version = Some("other-version".into()),
        |r| r.body_sha256 = [32; 32],
    ];
    // Project two has no reference yet: only the shared FK can reject these.
    for edit in edits {
        let mut changed = delivery.clone();
        changed.id = DomainEventId::generate();
        edit(&mut changed);
        assert_eq!(
            WorkflowRepository::record_delivery(f.second.as_ref(), operator, changed)
                .await
                .unwrap_err(),
            WorkflowFailure::Conflict
        );
    }
    let second = WorkflowRepository::record_delivery(
        f.second.as_ref(),
        operator,
        DeliveryRecord {
            id: DomainEventId::generate(),
            ..delivery.clone()
        },
    )
    .await
    .unwrap();
    assert_ne!(first, second);
    assert_eq!(
        WorkflowRepository::record_delivery(
            f.second.as_ref(),
            operator,
            DeliveryRecord {
                id: first,
                external_id: "rollback-delivery-key".into(),
                ..delivery.clone()
            }
        )
        .await
        .unwrap_err(),
        WorkflowFailure::Conflict
    );
    assert_eq!(
        WorkflowRepository::record_delivery(
            f.first.as_ref(),
            operator,
            DeliveryRecord {
                id: DomainEventId::generate(),
                ..delivery.clone()
            }
        )
        .await
        .unwrap(),
        second
    );
    let simultaneous = DeliveryRecord {
        id: DomainEventId::generate(),
        external_id: "concurrent-shared-delivery".into(),
        ..delivery.clone()
    };
    let (left, right) = tokio::join!(
        WorkflowRepository::record_delivery(f.first.as_ref(), f.grant, simultaneous.clone()),
        WorkflowRepository::record_delivery(
            f.second.as_ref(),
            operator,
            DeliveryRecord {
                id: DomainEventId::generate(),
                ..simultaneous.clone()
            }
        ),
    );
    assert_ne!(left.unwrap(), right.unwrap());
    let mut tx = crate::context::begin_active_tenant(&f.second.pool, operator.tenant_context())
        .await
        .unwrap();
    let visible:Vec<uuid::Uuid>=sqlx::query_scalar("SELECT id FROM linex.task_deliveries WHERE provider_delivery_id='shared-delivery' ORDER BY id").fetch_all(&mut *tx).await.unwrap();
    assert_eq!(visible, vec![second.as_uuid()]);
    tx.commit().await.unwrap();
    for query in [
        sqlx::query("SELECT * FROM linex.provider_delivery_identities"),
        sqlx::query("UPDATE linex.provider_delivery_identities SET event_kind='changed'"),
        sqlx::query("DELETE FROM linex.provider_delivery_identities"),
    ] {
        let mut tx = crate::context::begin_active_tenant(&f.first.pool, operator.tenant_context())
            .await
            .unwrap();
        let error = query.execute(&mut *tx).await.unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().code().as_deref(),
            Some("42501")
        );
        tx.rollback().await.unwrap();
    }
    let task = WorkflowRepository::create_task(
        f.first.as_ref(),
        operator,
        TaskSeed {
            settings_revision: h.id,
            settings_number: h.number,
            ..f.seed("shared-project-task")
        },
    )
    .await
    .unwrap();
    let command = CommandRecord {
        id: DomainEventId::generate(),
        task_id: task.id,
        expected_revision: task.revision,
        origin: WorkflowOrigin::GitHub,
        kind: TaskCommandKind::Continue,
        source_id: "shared-project-comment".into(),
        source_version: Some("1".into()),
        provider_actor_id: Some("synthetic-actor".into()),
        delivery_id: Some(first),
        fingerprint: [7; 32],
        instruction: None,
        head_sha: None,
    };
    assert_eq!(
        WorkflowRepository::record_command(f.first.as_ref(), operator, command.clone())
            .await
            .unwrap_err(),
        // The invisible delivery cannot supply the required scoped connection.
        WorkflowFailure::History(HistoryError::InvalidInput)
    );
    WorkflowRepository::record_command(
        f.second.as_ref(),
        operator,
        CommandRecord {
            delivery_id: Some(second),
            ..command
        },
    )
    .await
    .unwrap();
    assert_eq!(
        WorkflowRepository::record_delivery(f.first.as_ref(), f.foreign, delivery.clone())
            .await
            .unwrap_err(),
        WorkflowFailure::Conflict
    );
    let mut unselected = delivery.clone();
    unselected.connection_id = linex_domain::ProviderConnectionId::generate();
    assert_eq!(
        WorkflowRepository::record_delivery(f.first.as_ref(), operator, unselected)
            .await
            .unwrap_err(),
        WorkflowFailure::Conflict
    );
    let mut c = migration_connection(&f.migration).await;
    let mut tx = c.begin().await.unwrap();
    sqlx::query("ALTER TABLE linex.provider_delivery_identities DISABLE ROW LEVEL SECURITY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let count:i64=sqlx::query_scalar("SELECT count(*) FROM linex.provider_delivery_identities WHERE organization_id=$1 AND provider_delivery_id IN ('shared-delivery','concurrent-shared-delivery')").bind(f.owner.organization_id().as_uuid()).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(count, 2);
    let rolled_back:i64=sqlx::query_scalar("SELECT count(*) FROM linex.provider_delivery_identities WHERE provider_delivery_id='rollback-delivery-key'").fetch_one(&mut *tx).await.unwrap();
    assert_eq!(rolled_back, 0);
    tx.rollback().await.unwrap();
    f.first
        .change_project_role(
            roles,
            None,
            assignment.id,
            assignment.revision,
            ProjectRole::Viewer,
        )
        .await
        .unwrap();
    assert_eq!(
        WorkflowRepository::record_delivery(f.first.as_ref(), operator, delivery)
            .await
            .unwrap_err(),
        WorkflowFailure::Access(TenancyFailure::Forbidden)
    );
    let mut tx = crate::context::begin_active_tenant(&f.second.pool, operator.tenant_context())
        .await
        .unwrap();
    let error=sqlx::query("INSERT INTO linex.provider_delivery_identities(organization_id,provider,github_connection_id,provider_delivery_id,event_kind,provider_api_version,source_version,body_sha256,received_at) VALUES($1,'github',$2,'viewer-invented-delivery','check_run','','',$3,clock_timestamp()) ON CONFLICT DO NOTHING")
        .bind(f.owner.organization_id().as_uuid()).bind(f.mappings.github_connection_id.as_uuid()).bind([31_u8;32].as_slice()).execute(&mut *tx).await.unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("42501")
    );
    tx.rollback().await.unwrap();
}
