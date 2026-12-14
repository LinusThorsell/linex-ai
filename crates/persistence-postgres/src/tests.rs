use std::{borrow::Cow, collections::BTreeSet, future::Future, sync::Arc, time::Duration};

#[path = "github_connections/tests.rs"]
mod github_contract;
#[path = "key_lifecycle/tests.rs"]
mod key_lifecycle_contract;
#[path = "projects/tests.rs"]
mod project_contract;

struct PlaneConnectionFixture {
    first: Arc<PostgresPersistence>,
    second: Arc<PostgresPersistence>,
    migration_url: String,
    owner: OrganizationOwnerContext,
    other: OrganizationOwnerContext,
    admin_user: AuthenticatedUserContext,
    admin_identity: linex_application::AuthenticatedIdentity,
}

fn plane_runtime_pool(runtime_url: &str, connections: u32) -> Arc<PostgresPersistence> {
    Arc::new(
        PostgresPersistence::connect_lazy(
            runtime_options(runtime_url),
            RuntimePoolConfig::new(connections).unwrap(),
        )
        .unwrap(),
    )
}

async fn plane_owner(
    persistence: &PostgresPersistence,
    user: AuthenticatedUserContext,
    org: OrganizationId,
) -> OrganizationOwnerContext {
    let basis = persistence
        .membership_authorization(user, org)
        .await
        .unwrap();
    authorize_organization_owner(authorize_organization_member(user, org, basis).unwrap()).unwrap()
}

async fn plane_connection_fixture(pool_connections: u32) -> PlaneConnectionFixture {
    let runtime_url = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    let migration_url = required_test_url("LINEX_TEST_DATABASE_MIGRATION_URL");
    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
    let first = plane_runtime_pool(&runtime_url, pool_connections);
    let second = plane_runtime_pool(&runtime_url, pool_connections);
    let mut identities = Vec::new();
    for (id, login, email) in [
        (30_001, "plane-admin", "plane-admin@example.invalid"),
        (30_002, "plane-owner", "plane-owner@example.invalid"),
        (30_003, "plane-other", "plane-other@example.invalid"),
        (30_004, "plane-member", "plane-member@example.invalid"),
    ] {
        identities.push(
            first
                .resolve_and_refresh(provider_identity(id, login, Some((email, true))))
                .await
                .unwrap(),
        );
    }
    let admin_user = AuthenticatedUserContext::from_authenticated_session(
        identities[0].user_id,
        CorrelationId::generate(),
    );
    let admin = authorize_platform_administrator(
        admin_user,
        &identities[0],
        &BTreeSet::from([30_001]),
        PlatformScope::Global,
    )
    .unwrap();
    let alpha = OrganizationId::generate();
    let beta = OrganizationId::generate();
    for (org, email, key) in [
        (alpha, "plane-owner@example.invalid", 201),
        (beta, "plane-other@example.invalid", 202),
    ] {
        first
            .create_organization(
                admin,
                CreateOrganizationCommand {
                    organization_id: org,
                    display_name: OrganizationName::new("Duplicate name").unwrap(),
                    first_membership_id: MembershipId::generate(),
                    first_owner_email: NormalizedEmail::new(email).unwrap(),
                    idempotency: test_idempotency(key),
                },
            )
            .await
            .unwrap();
    }
    let owner_user = AuthenticatedUserContext::from_authenticated_session(
        identities[1].user_id,
        CorrelationId::generate(),
    );
    let other_user = AuthenticatedUserContext::from_authenticated_session(
        identities[2].user_id,
        CorrelationId::generate(),
    );
    let owner = plane_owner(&first, owner_user, alpha).await;
    let other = plane_owner(&first, other_user, beta).await;
    let admin_identity = identities.remove(0);
    PlaneConnectionFixture {
        first,
        second,
        migration_url,
        owner,
        other,
        admin_user,
        admin_identity,
    }
}

fn plane_connection_command(
    connection_id: linex_domain::ProviderConnectionId,
    version_id: linex_domain::CredentialVersionId,
    nonce: u8,
    key: u8,
) -> linex_application::connections::CreateConnection {
    use linex_application::connections::{
        ConnectionMetadata, CreateConnection, EncryptedCredential,
    };
    CreateConnection {
        id: connection_id,
        version_id,
        metadata: ConnectionMetadata::new("  Shared tracker  ", "team-a".to_owned()).unwrap(),
        envelope: EncryptedCredential {
            algorithm: "AES-256-GCM".to_owned(),
            key_version: "test-key-v1".to_owned(),
            nonce: vec![nonce; 12],
            ciphertext: vec![0xA7; 48],
        },
        idempotency: test_idempotency(key),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
#[allow(
    clippy::too_many_lines,
    reason = "one serialized fixture proves the coupled M3.2 database boundaries"
)]
async fn postgres_m3_2_contract() {
    use linex_application::connections::{
        ConnectionAuthority, ConnectionHealth, ConnectionOperationKind, ConnectionRepository,
        DiscoveredProject,
    };
    use linex_domain::{CredentialVersionId, ProviderConnectionId};
    let PlaneConnectionFixture {
        first,
        second,
        migration_url,
        owner,
        other,
        admin_user,
        admin_identity,
        ..
    } = plane_connection_fixture(4).await;
    let alpha = owner.organization_id();
    let authority = ConnectionAuthority::Owner(owner);
    let other_authority = ConnectionAuthority::Owner(other);
    let id = ProviderConnectionId::generate();
    let version_id = CredentialVersionId::generate();
    let created = ConnectionRepository::create(
        first.as_ref(),
        authority.clone(),
        plane_connection_command(id, version_id, 1, 203),
    )
    .await
    .unwrap();
    assert_eq!(created.display_name, "Shared tracker");
    assert_eq!(created.health, ConnectionHealth::Unchecked);
    let replay = ConnectionRepository::create(
        second.as_ref(),
        authority.clone(),
        plane_connection_command(
            ProviderConnectionId::generate(),
            CredentialVersionId::generate(),
            2,
            203,
        ),
    )
    .await
    .unwrap();
    assert_eq!(replay.id, id);
    let mut changed = plane_connection_command(
        ProviderConnectionId::generate(),
        CredentialVersionId::generate(),
        3,
        203,
    );
    changed.idempotency.request_fingerprint = [0; 32];
    assert!(matches!(
        ConnectionRepository::create(first.as_ref(), authority.clone(), changed).await,
        Err(TenancyFailure::IdempotencyKeyReused)
    ));
    assert!(matches!(
        first.read(other_authority.clone(), id).await,
        Err(TenancyFailure::NotFound)
    ));
    assert!(
        first
            .list(other_authority.clone(), None, 25)
            .await
            .unwrap()
            .items
            .is_empty()
    );
    assert!(matches!(
        first
            .remove(authority.clone(), id, Revision::new(2).unwrap())
            .await,
        Err(TenancyFailure::RevisionConflict)
    ));
    assert_eq!(
        first.required_key_versions().await.unwrap(),
        vec!["test-key-v1"]
    );

    let mut immutable = crate::context::begin_member(first.test_pool(), owner.member())
        .await
        .unwrap();
    let changed = sqlx::query("UPDATE linex.plane_credential_versions SET ciphertext=$1 WHERE organization_id=$2 AND connection_id=$3")
        .bind(vec![0_u8;48]).bind(alpha.as_uuid()).bind(id.as_uuid())
        .execute(&mut *immutable).await.unwrap().rows_affected();
    assert_eq!(changed, 0);
    immutable.rollback().await.unwrap();

    let mut invalid_id = crate::context::begin_member(first.test_pool(), owner.member())
        .await
        .unwrap();
    let invalid = sqlx::query("INSERT INTO linex.plane_connections (id,organization_id,display_name,workspace_slug,revision,current_version_id,check_sequence,created_at) VALUES ('00000000-0000-0000-0000-000000000000',$1,'Invalid UUID','team-a',1,$2,0,clock_timestamp())")
        .bind(alpha.as_uuid()).bind(CredentialVersionId::generate().as_uuid()).execute(&mut *invalid_id).await.unwrap_err();
    assert_eq!(
        invalid
            .as_database_error()
            .and_then(sqlx::error::DatabaseError::code)
            .as_deref(),
        Some("23514")
    );
    invalid_id.rollback().await.unwrap();

    let operation = first
        .request_operation(
            authority.clone(),
            id,
            created.revision,
            ConnectionOperationKind::Discover,
            "team-a".to_owned(),
            test_idempotency(204),
        )
        .await
        .unwrap();
    let replay = second
        .request_operation(
            authority.clone(),
            id,
            created.revision,
            ConnectionOperationKind::Discover,
            "team-a".to_owned(),
            test_idempotency(204),
        )
        .await
        .unwrap();
    assert_eq!(replay.id, operation.id);
    let lease = ConnectionRepository::claim(first.as_ref(), authority.clone(), id, operation.id)
        .await
        .unwrap()
        .unwrap();
    assert!(
        ConnectionRepository::claim(second.as_ref(), authority.clone(), id, operation.id)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        first
            .credential(authority.clone(), lease.clone())
            .await
            .unwrap()
            .ciphertext,
        vec![0xA7; 48]
    );
    // A newer completed check remains current even if an older request finishes last.
    let newer = first
        .request_operation(
            authority.clone(),
            id,
            created.revision,
            ConnectionOperationKind::Test,
            "team-a".to_owned(),
            test_idempotency(205),
        )
        .await
        .unwrap();
    let newer_lease = ConnectionRepository::claim(second.as_ref(), authority.clone(), id, newer.id)
        .await
        .unwrap()
        .unwrap();
    second
        .complete(
            authority.clone(),
            newer_lease,
            ConnectionHealth::Denied,
            Vec::new(),
            false,
            None,
        )
        .await
        .unwrap();
    first
        .complete(
            authority.clone(),
            lease.clone(),
            ConnectionHealth::Healthy,
            vec![DiscoveredProject {
                id: "a54496f6-df5a-4f4f-a5a8-907d1a1290a1".to_owned(),
                name: "Duplicate project".to_owned(),
            }],
            true,
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        first.read(authority.clone(), id).await.unwrap().health,
        ConnectionHealth::Denied
    );
    assert!(
        first
            .operation(authority.clone(), id, operation.id)
            .await
            .unwrap()
            .complete
    );
    assert!(matches!(
        first
            .complete(
                authority.clone(),
                lease,
                ConnectionHealth::Healthy,
                Vec::new(),
                true,
                None
            )
            .await,
        Err(TenancyFailure::Forbidden)
    ));

    eprintln!("Plane operation ordering and stale completion checks passed.");

    // Expired leases recover on another pool and fence every older credential checkout.
    let recovery = first
        .request_operation(
            authority.clone(),
            id,
            created.revision,
            ConnectionOperationKind::Test,
            "team-a".to_owned(),
            test_idempotency(210),
        )
        .await
        .unwrap();
    let expired = ConnectionRepository::claim(first.as_ref(), authority.clone(), id, recovery.id)
        .await
        .unwrap()
        .unwrap();
    let mut expire = migration_connection(&migration_url).await;
    expire
        .execute("ALTER TABLE linex.plane_connection_operations DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("UPDATE linex.plane_connection_operations SET lease_until=clock_timestamp()-interval '1 second' WHERE id=$1").bind(recovery.id.as_uuid()).execute(&mut expire).await.unwrap();
    expire
        .execute("ALTER TABLE linex.plane_connection_operations ENABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    drop(expire);
    let recovered =
        ConnectionRepository::claim(second.as_ref(), authority.clone(), id, recovery.id)
            .await
            .unwrap()
            .unwrap();
    assert!(recovered.fence > expired.fence);
    assert_eq!(recovered.attempt, 2);
    assert!(matches!(
        first.credential(authority.clone(), expired).await,
        Err(TenancyFailure::Forbidden)
    ));
    second
        .complete(
            authority.clone(),
            recovered,
            ConnectionHealth::Healthy,
            Vec::new(),
            false,
            None,
        )
        .await
        .unwrap();

    // A crashed final attempt becomes an independently recorded unavailable check.
    let exhausted = first
        .request_operation(
            authority.clone(),
            id,
            created.revision,
            ConnectionOperationKind::Test,
            "team-a".to_owned(),
            test_idempotency(211),
        )
        .await
        .unwrap();
    let exhausted_lease =
        ConnectionRepository::claim(first.as_ref(), authority.clone(), id, exhausted.id)
            .await
            .unwrap()
            .unwrap();
    let mut fixture = migration_connection(&migration_url).await;
    fixture
        .execute("ALTER TABLE linex.plane_connection_operations DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("UPDATE linex.plane_connection_operations SET attempts=4,lease_until=clock_timestamp()-interval '1 second' WHERE id=$1")
        .bind(exhausted.id.as_uuid()).execute(&mut fixture).await.unwrap();
    fixture
        .execute("ALTER TABLE linex.plane_connection_operations ENABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    drop(fixture);
    assert!(
        ConnectionRepository::claim(second.as_ref(), authority.clone(), id, exhausted.id)
            .await
            .unwrap()
            .is_none()
    );
    let failed = first
        .operation(authority.clone(), id, exhausted.id)
        .await
        .unwrap();
    assert_eq!(failed.health, ConnectionHealth::Unavailable);
    assert_eq!(
        first.read(authority.clone(), id).await.unwrap().health,
        ConnectionHealth::Unavailable
    );
    assert!(matches!(
        first.credential(authority.clone(), exhausted_lease).await,
        Err(TenancyFailure::Forbidden)
    ));

    // Exhausted automatic retries still expose the authoritative throttle deadline.
    let throttled = first
        .request_operation(
            authority.clone(),
            id,
            created.revision,
            ConnectionOperationKind::Test,
            "team-a".to_owned(),
            test_idempotency(212),
        )
        .await
        .unwrap();
    let throttle_lease =
        ConnectionRepository::claim(first.as_ref(), authority.clone(), id, throttled.id)
            .await
            .unwrap()
            .unwrap();
    second
        .complete(
            authority.clone(),
            throttle_lease,
            ConnectionHealth::RateLimited,
            Vec::new(),
            false,
            None,
        )
        .await
        .unwrap();
    let failed = first
        .operation(authority.clone(), id, throttled.id)
        .await
        .unwrap();
    assert_eq!(
        failed.state,
        linex_application::connections::ConnectionOperationState::Failed
    );
    assert!(failed.retry_at.is_some());
    let health = first.read(authority.clone(), id).await.unwrap();
    assert_eq!(health.health, ConnectionHealth::RateLimited);
    assert_eq!(health.retry_at, failed.retry_at);

    let pending = first
        .request_operation(
            authority.clone(),
            id,
            created.revision,
            ConnectionOperationKind::Test,
            "team-a".to_owned(),
            test_idempotency(206),
        )
        .await
        .unwrap();
    let delayed = ConnectionRepository::claim(first.as_ref(), authority.clone(), id, pending.id)
        .await
        .unwrap()
        .unwrap();
    first
        .remove(authority.clone(), id, created.revision)
        .await
        .unwrap();
    assert!(matches!(
        second.credential(authority.clone(), delayed.clone()).await,
        Err(TenancyFailure::Forbidden)
    ));
    assert!(matches!(
        second
            .complete(
                authority.clone(),
                delayed,
                ConnectionHealth::Healthy,
                Vec::new(),
                false,
                None
            )
            .await,
        Err(TenancyFailure::Forbidden)
    ));
    assert!(
        first
            .list(authority.clone(), None, 25)
            .await
            .unwrap()
            .items
            .is_empty()
    );
    assert!(matches!(
        first.read(authority.clone(), id).await,
        Err(TenancyFailure::NotFound)
    ));
    assert_eq!(
        first
            .operation(authority.clone(), id, pending.id)
            .await
            .unwrap()
            .state,
        linex_application::connections::ConnectionOperationState::Canceled
    );

    // Forced RLS rejects cross-tenant IDs and clears pooled transaction context.
    let mut cross = crate::context::begin_member(first.test_pool(), other.member())
        .await
        .unwrap();
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM linex.plane_credential_versions WHERE connection_id=$1",
    )
    .bind(id.as_uuid())
    .fetch_one(&mut *cross)
    .await
    .unwrap();
    assert_eq!(count, 0);
    cross.rollback().await.unwrap();
    let mut missing = first.test_pool().begin().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.plane_connections")
        .fetch_one(&mut *missing)
        .await
        .unwrap();
    assert_eq!(count, 0);
    missing.rollback().await.unwrap();

    // Exact expired-key replacement works independently of unrelated expired backlog.
    let mut fixture = migration_connection(&migration_url).await;
    fixture
        .execute("ALTER TABLE linex.plane_connection_idempotency DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("UPDATE linex.plane_connection_idempotency SET expires_at=clock_timestamp()-interval '1 second' WHERE organization_id=$1")
        .bind(alpha.as_uuid()).execute(&mut fixture).await.unwrap();
    fixture
        .execute("ALTER TABLE linex.plane_connection_idempotency ENABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    drop(fixture);
    let replacement = || {
        let mut input = plane_connection_command(
            ProviderConnectionId::generate(),
            CredentialVersionId::generate(),
            5,
            203,
        );
        input.idempotency.request_fingerprint = [0xCF; 32];
        input
    };
    let (one, two) = tokio::join!(
        ConnectionRepository::create(first.as_ref(), authority.clone(), replacement()),
        ConnectionRepository::create(second.as_ref(), authority.clone(), replacement())
    );
    let one = one.unwrap();
    assert_eq!(one.id, two.unwrap().id);
    assert_ne!(one.id, id);

    // Revoking current Owner authority before delayed use prevents credential checkout.
    let revocable = ConnectionRepository::create(
        first.as_ref(),
        authority.clone(),
        plane_connection_command(
            ProviderConnectionId::generate(),
            CredentialVersionId::generate(),
            4,
            207,
        ),
    )
    .await
    .unwrap();
    let op = first
        .request_operation(
            authority.clone(),
            revocable.id,
            revocable.revision,
            ConnectionOperationKind::Test,
            "team-a".to_owned(),
            test_idempotency(208),
        )
        .await
        .unwrap();
    let delayed =
        ConnectionRepository::claim(first.as_ref(), authority.clone(), revocable.id, op.id)
            .await
            .unwrap()
            .unwrap();
    let admin_alpha = authorize_platform_administrator(
        admin_user,
        &admin_identity,
        &BTreeSet::from([30_001]),
        PlatformScope::Organization(alpha),
    )
    .unwrap();
    first
        .add_membership_as_admin(
            admin_alpha,
            &AdministrativeReason::new("Add another Owner for revocation proof").unwrap(),
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("plane-member@example.invalid").unwrap(),
                role: OrganizationRole::Owner,
                idempotency: test_idempotency(209),
            },
        )
        .await
        .unwrap();
    first
        .change_membership_as_admin(
            admin_alpha,
            &AdministrativeReason::new("Revoke delayed check authority").unwrap(),
            owner.membership_id(),
            Revision::new(1).unwrap(),
            OrganizationRole::Member,
        )
        .await
        .unwrap();
    assert!(matches!(
        second.credential(authority, delayed).await,
        Err(TenancyFailure::Forbidden)
    ));
    let admin_access = ConnectionAuthority::Administrator {
        context: admin_alpha,
        reason: AdministrativeReason::new("Inspect connection for support").unwrap(),
    };
    assert!(first.read(admin_access.clone(), revocable.id).await.is_ok());
    assert_eq!(
        first
            .operation(admin_access, revocable.id, op.id)
            .await
            .unwrap()
            .state,
        linex_application::connections::ConnectionOperationState::Canceled
    );
    let mut audit = migration_connection(&migration_url).await;
    // Fixture-only owner inspection, restored before readiness checks.
    sqlx::query("ALTER TABLE linex.audit_events DISABLE ROW LEVEL SECURITY")
        .execute(&mut audit)
        .await
        .unwrap();
    let audit_count:i64=sqlx::query_scalar("SELECT count(*) FROM linex.audit_events WHERE action='connection.admin_access' AND organization_id=$1").bind(alpha.as_uuid()).fetch_one(&mut audit).await.unwrap();
    assert!(audit_count > 0);
    let denied_count:i64=sqlx::query_scalar("SELECT count(*) FROM linex.audit_events WHERE action='connection.check_forbidden' AND target_id=$1 AND after_state->>'result'='forbidden'").bind(op.id.as_uuid()).fetch_one(&mut audit).await.unwrap();
    assert_eq!(denied_count, 1);
    sqlx::query("ALTER TABLE linex.audit_events ENABLE ROW LEVEL SECURITY")
        .execute(&mut audit)
        .await
        .unwrap();
    first.close().await;
    second.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
#[allow(
    clippy::too_many_lines,
    reason = "one persisted check qualifies concurrent admission, throttling and replica restart"
)]
async fn postgres_m3_2_admission_contract() {
    use linex_application::connections::{
        ConnectionAuthority, ConnectionOperationKind, ConnectionRepository,
        limiter::{Admission, ConnectionRequestGate, RatePolicy, RequestPriority},
    };
    use linex_domain::{CredentialVersionId, ProviderConnectionId};

    // Both pools can submit a request concurrently for each of the eight
    // contenders, exceeding the six-token routine budget.
    const CONTENDERS_PER_POOL: u32 = 4;
    let runtime_url = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    let migration_url = required_test_url("LINEX_TEST_DATABASE_MIGRATION_URL");
    migrate(&runtime_url, &migration_url).await;
    let first = plane_runtime_pool(&runtime_url, CONTENDERS_PER_POOL);
    let second = plane_runtime_pool(&runtime_url, CONTENDERS_PER_POOL);
    let owner = plane_admission_owner(&first, &second).await;
    let authority = ConnectionAuthority::Owner(owner);
    let id = ProviderConnectionId::generate();
    let created = ConnectionRepository::create(
        first.as_ref(),
        authority.clone(),
        plane_connection_command(id, CredentialVersionId::generate(), 1, 203),
    )
    .await
    .unwrap();
    // Establish the TLS connections before issuing the lease. The requests
    // below contend for the database budget using two already connected pools.
    let warm_pool = async |persistence: &PostgresPersistence| {
        let mut connections = Vec::new();
        for _ in 0..CONTENDERS_PER_POOL {
            connections.push(persistence.test_pool().acquire().await.unwrap());
        }
    };
    tokio::join!(warm_pool(&first), warm_pool(&second));
    eprintln!("Plane admission pools are connected.");
    let operation = first
        .request_operation(
            authority.clone(),
            id,
            created.revision,
            ConnectionOperationKind::Discover,
            "team-a".to_owned(),
            test_idempotency(204),
        )
        .await
        .unwrap();
    let lease = ConnectionRepository::claim(first.as_ref(), authority.clone(), id, operation.id)
        .await
        .unwrap()
        .unwrap();
    let policy = RatePolicy::new(8, 2, 60).unwrap();
    let ready = Arc::new(tokio::sync::Barrier::new(
        usize::try_from(CONTENDERS_PER_POOL * 2 + 1).unwrap(),
    ));
    let mut callers = Vec::new();
    for index in 0..CONTENDERS_PER_POOL * 2 {
        let pool = if index % 2 == 0 {
            first.clone()
        } else {
            second.clone()
        };
        let auth = authority.clone();
        let lease = lease.clone();
        let ready = ready.clone();
        callers.push(tokio::spawn(async move {
            ready.wait().await;
            pool.reserve(auth, lease, policy, RequestPriority::Routine)
                .await
                .unwrap()
        }));
    }
    ready.wait().await;
    let mut admitted = 0;
    for caller in callers {
        admitted += usize::from(matches!(caller.await.unwrap(), Admission::Reserved(_)));
    }
    assert_eq!(admitted, 6, "separate pools must reserve each token once");
    eprintln!("Plane concurrent admission reserved the expected six tokens.");
    for _ in 0..2 {
        assert!(matches!(
            second
                .reserve(
                    authority.clone(),
                    lease.clone(),
                    policy,
                    RequestPriority::Critical
                )
                .await
                .unwrap(),
            Admission::Reserved(_)
        ));
    }
    assert!(matches!(
        first
            .reserve(
                authority.clone(),
                lease.clone(),
                policy,
                RequestPriority::Critical
            )
            .await
            .unwrap(),
        Admission::WaitUntil(_)
    ));

    let observed = linex_application::ports::providers::RateObservation {
        remaining: Some(0),
        reset_at: None,
        retry_after_seconds: Some(120),
    };
    first
        .observe(
            authority.clone(),
            lease.clone(),
            linex_application::connections::limiter::Reservation { generation: 1 },
            observed,
            true,
        )
        .await
        .unwrap();
    second
        .observe(
            authority.clone(),
            lease.clone(),
            linex_application::connections::limiter::Reservation { generation: 1 },
            linex_application::ports::providers::RateObservation {
                remaining: Some(60),
                reset_at: None,
                retry_after_seconds: Some(1),
            },
            false,
        )
        .await
        .unwrap();
    let restarted = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(1).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        restarted
            .reserve(
                authority.clone(),
                lease.clone(),
                policy,
                RequestPriority::Critical
            )
            .await
            .unwrap(),
        Admission::WaitUntil(_)
    ));
    restarted.close().await;
    first.close().await;
    second.close().await;
}

async fn plane_admission_owner(
    first: &PostgresPersistence,
    second: &PostgresPersistence,
) -> OrganizationOwnerContext {
    let (admin, owner) = tokio::try_join!(
        first.resolve_and_refresh(provider_identity(30_011, "plane-admission-admin", None)),
        second.resolve_and_refresh(provider_identity(
            30_012,
            "plane-admission-owner",
            Some(("plane-admission-owner@example.invalid", true)),
        )),
    )
    .unwrap();
    let administrator = authorize_platform_administrator(
        AuthenticatedUserContext::from_authenticated_session(
            admin.user_id,
            CorrelationId::generate(),
        ),
        &admin,
        &BTreeSet::from([30_011]),
        PlatformScope::Global,
    )
    .unwrap();
    let org = OrganizationId::generate();
    first
        .create_organization(
            administrator,
            CreateOrganizationCommand {
                organization_id: org,
                display_name: OrganizationName::new("Plane admission fixture").unwrap(),
                first_membership_id: MembershipId::generate(),
                first_owner_email: NormalizedEmail::new("plane-admission-owner@example.invalid")
                    .unwrap(),
                idempotency: test_idempotency(221),
            },
        )
        .await
        .unwrap();
    plane_owner(
        first,
        AuthenticatedUserContext::from_authenticated_session(
            owner.user_id,
            CorrelationId::generate(),
        ),
        org,
    )
    .await
}

async fn plane_fixture_with_connection()
-> (PlaneConnectionFixture, linex_domain::ProviderConnectionId) {
    use linex_application::connections::{ConnectionAuthority, ConnectionRepository};
    use linex_domain::{CredentialVersionId, ProviderConnectionId};

    let fixture = plane_connection_fixture(4).await;
    let connection = ConnectionRepository::create(
        fixture.first.as_ref(),
        ConnectionAuthority::Owner(fixture.owner),
        plane_connection_command(
            ProviderConnectionId::generate(),
            CredentialVersionId::generate(),
            2,
            205,
        ),
    )
    .await
    .unwrap();
    (fixture, connection.id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn postgres_m3_2_recovery_contract() {
    let (fixture, id) = plane_fixture_with_connection().await;
    assert_health_is_workspace_scoped(&fixture.first, &fixture.second, fixture.owner, id).await;
    assert_abandoned_checks_release_admission(
        &fixture.first,
        &fixture.second,
        fixture.owner,
        id,
        &fixture.migration_url,
    )
    .await;
    fixture.first.close().await;
    fixture.second.close().await;
}

#[tokio::test]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn postgres_m3_2_plans_contract() {
    let (fixture, id) = plane_fixture_with_connection().await;
    assert_plane_query_plans(&fixture.first, fixture.owner, id, &fixture.migration_url).await;
    fixture.first.close().await;
    fixture.second.close().await;
}

#[allow(
    clippy::too_many_lines,
    reason = "one coupled scenario proves abandoned admission, races, fencing and audit history"
)]
async fn assert_abandoned_checks_release_admission(
    first: &PostgresPersistence,
    second: &PostgresPersistence,
    owner: linex_application::OrganizationOwnerContext,
    id: linex_domain::ProviderConnectionId,
    migration_url: &str,
) {
    use linex_application::connections::{
        ConnectionAuthority, ConnectionHealth, ConnectionOperationKind, ConnectionOperationState,
        ConnectionRepository,
    };
    let authority = ConnectionAuthority::Owner(owner);
    let mut operations = Vec::new();
    let baseline = first.read(authority.clone(), id).await.unwrap();
    let mut stale_lease = None;
    for key in 220..224 {
        let op = first
            .request_operation(
                authority.clone(),
                id,
                Revision::new(1).unwrap(),
                ConnectionOperationKind::Test,
                "team-a".to_owned(),
                test_idempotency(key),
            )
            .await
            .unwrap();
        if key != 223 {
            let lease = ConnectionRepository::claim(first, authority.clone(), id, op.id)
                .await
                .unwrap()
                .unwrap();
            if key == 222 {
                stale_lease = Some(lease);
            } else {
                first
                    .complete(
                        authority.clone(),
                        lease,
                        ConnectionHealth::Unavailable,
                        Vec::new(),
                        false,
                        Some(60),
                    )
                    .await
                    .unwrap();
            }
        }
        operations.push(op);
    }
    assert!(matches!(
        second
            .request_operation(
                authority.clone(),
                id,
                Revision::new(1).unwrap(),
                ConnectionOperationKind::Test,
                "team-a".to_owned(),
                test_idempotency(224)
            )
            .await,
        Err(TenancyFailure::InvalidTransition)
    ));
    // Database-observed fixture time avoids sleeps. Cover abandoned retry,
    // crashed running lease and never-polled initial request together.
    let mut tx = migration_connection(migration_url).await;
    tx.execute("ALTER TABLE linex.plane_connection_operations DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("UPDATE linex.plane_connection_operations SET created_at=clock_timestamp()-interval '5 minutes',lease_until=CASE WHEN lease_until IS NULL THEN NULL ELSE clock_timestamp()-interval '2 minutes' END,retry_at=CASE WHEN retry_at IS NULL THEN NULL ELSE clock_timestamp()-interval '2 minutes' END WHERE organization_id=$1 AND connection_id=$2 AND state IN ('pending','running')")
        .bind(owner.member().organization_id().as_uuid()).bind(id.as_uuid()).execute(&mut tx).await.unwrap();
    tx.execute("ALTER TABLE linex.plane_connection_operations ENABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    drop(tx);
    // Two replicas race to admit replacements without any old operation ID.
    let (one, two) = tokio::join!(
        first.request_operation(
            authority.clone(),
            id,
            Revision::new(1).unwrap(),
            ConnectionOperationKind::Test,
            "team-a".to_owned(),
            test_idempotency(224)
        ),
        second.request_operation(
            authority.clone(),
            id,
            Revision::new(1).unwrap(),
            ConnectionOperationKind::Test,
            "team-a".to_owned(),
            test_idempotency(225)
        )
    );
    for op in operations {
        let canceled = first.operation(authority.clone(), id, op.id).await.unwrap();
        assert_eq!(canceled.state, ConnectionOperationState::Canceled);
        assert!(canceled.finished_at.is_some());
        assert!(canceled.retry_at.is_none());
    }
    // An exact replay preserves the original canceled operation.
    let replay = second
        .request_operation(
            authority.clone(),
            id,
            Revision::new(1).unwrap(),
            ConnectionOperationKind::Test,
            "team-a".to_owned(),
            test_idempotency(220),
        )
        .await
        .unwrap();
    assert_eq!(replay.state, ConnectionOperationState::Canceled);
    let stale = stale_lease.unwrap();
    assert!(matches!(
        first.credential(authority.clone(), stale.clone()).await,
        Err(TenancyFailure::Forbidden)
    ));
    assert!(matches!(
        first
            .complete(
                authority.clone(),
                stale,
                ConnectionHealth::Healthy,
                Vec::new(),
                false,
                None
            )
            .await,
        Err(TenancyFailure::Forbidden)
    ));
    let after = first.read(authority.clone(), id).await.unwrap();
    assert_eq!(after.health, baseline.health);
    assert_eq!(after.checked_at, baseline.checked_at);
    let mut audit = migration_connection(migration_url).await;
    audit
        .execute("ALTER TABLE linex.audit_events DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let audits: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.audit_events WHERE organization_id=$1 AND action='connection.check_abandoned'").bind(owner.member().organization_id().as_uuid()).fetch_one(&mut audit).await.unwrap();
    assert_eq!(audits, 4);
    audit
        .execute("ALTER TABLE linex.audit_events ENABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    drop(audit);
    for op in [one.unwrap(), two.unwrap()] {
        let lease = ConnectionRepository::claim(second, authority.clone(), id, op.id)
            .await
            .unwrap()
            .unwrap();
        second
            .complete(
                authority.clone(),
                lease,
                ConnectionHealth::Healthy,
                Vec::new(),
                false,
                None,
            )
            .await
            .unwrap();
    }
}

async fn assert_health_is_workspace_scoped(
    first: &PostgresPersistence,
    second: &PostgresPersistence,
    owner: linex_application::OrganizationOwnerContext,
    id: linex_domain::ProviderConnectionId,
) {
    use linex_application::connections::{
        ConnectionAuthority, ConnectionHealth, ConnectionOperationKind, ConnectionRepository,
    };
    let authority = ConnectionAuthority::Owner(owner);
    // Both successes and failures for B must leave A's health/times untouched.
    for (key, workspace, health) in [
        (226, "team-b", ConnectionHealth::Healthy),
        (227, "team-a", ConnectionHealth::Missing),
        (228, "team-b", ConnectionHealth::Healthy),
        (229, "team-a", ConnectionHealth::Healthy),
        (230, "team-b", ConnectionHealth::Missing),
    ] {
        let baseline = first.read(authority.clone(), id).await.unwrap();
        let op = first
            .request_operation(
                authority.clone(),
                id,
                baseline.revision,
                ConnectionOperationKind::Test,
                workspace.to_owned(),
                test_idempotency(key),
            )
            .await
            .unwrap();
        let lease = ConnectionRepository::claim(second, authority.clone(), id, op.id)
            .await
            .unwrap()
            .unwrap();
        second
            .complete(authority.clone(), lease, health, Vec::new(), false, None)
            .await
            .unwrap();
        let result = first.operation(authority.clone(), id, op.id).await.unwrap();
        assert_eq!(result.workspace_slug, workspace);
        assert_eq!(result.health, health);
        if workspace == "team-a" {
            assert_eq!(
                first.read(authority.clone(), id).await.unwrap().health,
                health
            );
            continue;
        }
        for connection in [
            first.read(authority.clone(), id).await.unwrap(),
            first
                .list(authority.clone(), None, 25)
                .await
                .unwrap()
                .items
                .into_iter()
                .find(|c| c.id == id)
                .unwrap(),
        ] {
            assert_eq!(connection.workspace_slug, "team-a");
            assert_eq!(connection.health, baseline.health);
            assert_eq!(connection.checked_at, baseline.checked_at);
            assert_eq!(connection.retry_at, baseline.retry_at);
        }
    }
}

async fn assert_plane_query_plans(
    persistence: &PostgresPersistence,
    owner: linex_application::OrganizationOwnerContext,
    connection_id: linex_domain::ProviderConnectionId,
    migration_url: &str,
) {
    let org = owner.member().organization_id();
    let mut fixture = crate::context::begin_member(persistence.test_pool(), owner.member())
        .await
        .unwrap();
    // Representative histories and a full organization page, under the runtime role.
    sqlx::query("WITH connections AS (INSERT INTO linex.plane_connections (id,organization_id,display_name,workspace_slug,revision,current_version_id,check_sequence,created_at) SELECT uuidv7(),$1,'Plan fixture','team-a',1,uuidv7(),0,clock_timestamp() FROM generate_series(1,2000) RETURNING id,current_version_id) INSERT INTO linex.plane_credential_versions (id,organization_id,connection_id,credential_type,algorithm,key_version,nonce,ciphertext,created_at) SELECT current_version_id,$1,id,'ticket_api_key','AES-256-GCM','test-key-v1',substring(uuid_send(id) FROM 5 FOR 12),decode(repeat('ab',48),'hex'),clock_timestamp() FROM connections")
        .bind(org.as_uuid()).execute(&mut *fixture).await.unwrap();
    sqlx::query("WITH operations AS (INSERT INTO linex.plane_connection_operations (id,organization_id,connection_id,credential_version_id,connection_revision,sequence,actor_user_id,administrative,kind,workspace_slug,state,fence,attempts,health,complete,created_at,finished_at) SELECT uuidv7(),$1,$2,c.current_version_id,1,10000+n,$3,false,'test','team-a','succeeded',1,1,'healthy',false,clock_timestamp(),clock_timestamp() FROM linex.plane_connections c CROSS JOIN generate_series(1,2000) n WHERE c.organization_id=$1 AND c.id=$2 RETURNING *) INSERT INTO linex.plane_connection_observations (organization_id,connection_id,operation_id,credential_version_id,connection_revision,sequence,health,checked_at) SELECT organization_id,connection_id,id,credential_version_id,connection_revision,sequence,health,clock_timestamp() FROM operations")
        .bind(org.as_uuid()).bind(connection_id.as_uuid()).bind(owner.user_id().as_uuid()).execute(&mut *fixture).await.unwrap();
    sqlx::query("INSERT INTO linex.plane_connection_limits (organization_id,connection_id,remaining,resets_at,blocked_until,generation) SELECT organization_id,id,60,clock_timestamp()+interval '1 minute',clock_timestamp(),1 FROM linex.plane_connections WHERE organization_id=$1 ON CONFLICT DO NOTHING")
        .bind(org.as_uuid()).execute(&mut *fixture).await.unwrap();
    fixture.commit().await.unwrap();
    let mut statistics = migration_connection(migration_url).await;
    for statement in [
        "ANALYZE linex.plane_connections",
        "ANALYZE linex.plane_connection_observations",
        "ANALYZE linex.plane_connection_operations",
        "ANALYZE linex.plane_connection_limits",
    ] {
        statistics.execute(statement).await.unwrap();
    }
    drop(statistics);
    let mut tx = crate::context::begin_member(persistence.test_pool(), owner.member())
        .await
        .unwrap();
    let page = sqlx::query_scalar::<_,String>("EXPLAIN (FORMAT TEXT) SELECT id FROM linex.plane_connections WHERE organization_id=$1 AND removed_at IS NULL AND id>$2 ORDER BY id LIMIT 26")
        .bind(org.as_uuid()).bind(connection_id.as_uuid()).fetch_all(&mut *tx).await.unwrap().join("\n");
    // PostgreSQL may prefer the primary key when almost every row belongs to
    // this tenant. Either ordered index keeps the keyset page bounded.
    assert!(
        page.contains("Index Scan") || page.contains("Index Only Scan"),
        "{page}"
    );
    assert!(
        page.contains("Index Cond:") && page.contains("id >") && page.contains("Limit"),
        "{page}"
    );
    assert!(!page.contains("Seq Scan on plane_connections"), "{page}");
    let health = sqlx::query_scalar::<_,String>("EXPLAIN (FORMAT TEXT) SELECT h.health FROM linex.plane_connection_observations h JOIN linex.plane_connection_operations o ON o.organization_id=h.organization_id AND o.connection_id=h.connection_id AND o.id=h.operation_id WHERE h.organization_id=$1 AND h.connection_id=$2 AND h.connection_revision=1 AND h.credential_version_id=(SELECT current_version_id FROM linex.plane_connections WHERE organization_id=$1 AND id=$2) AND o.workspace_slug='team-a' ORDER BY h.sequence DESC LIMIT 1")
        .bind(org.as_uuid()).bind(connection_id.as_uuid()).fetch_all(&mut *tx).await.unwrap().join("\n");
    assert!(
        health.contains("plane_connection_observations_latest"),
        "{health}"
    );
    let limiter = sqlx::query_scalar::<_,String>("EXPLAIN (FORMAT TEXT) SELECT remaining FROM linex.plane_connection_limits WHERE organization_id=$1 AND connection_id=$2 FOR UPDATE")
        .bind(org.as_uuid()).bind(connection_id.as_uuid()).fetch_all(&mut *tx).await.unwrap().join("\n");
    assert!(
        limiter.contains("plane_connection_limits_pkey"),
        "{limiter}"
    );
    assert!(limiter.contains("LockRows"), "{limiter}");
    tx.rollback().await.unwrap();
}

use linex_application::{
    AcceptedAuthorization, AddMembershipCommand, AddProjectRoleCommand, AuthFailure,
    AuthenticatedUserContext, AuthorizationBasis, CleanupBatchSize, CreateOrganizationCommand,
    CsrfToken, CurrentSessionInvalidator, IdempotencyInput, IdentityBootstrapRepository,
    ListProjectRoleAssignments, ManageProjectRoleAssignments, MembershipRecord,
    NormalizedProviderIdentity, OAuthAttemptCreate, OAuthAttemptStore, OAuthCallbackFinalizer,
    OAuthCompletionOutcome, OAuthCompletionStore, OAuthFailureFinalization, OAuthLoginFinalization,
    OrganizationOwnerContext, PlatformAdminContext, PlatformScope, PreAuthRateLimiter,
    ProjectProjectionRepository, ProtocolSecret, RecheckedAuthorization, RequestMerge,
    RetryAfterSeconds, SessionAuthenticator, SessionCleanupDecision, SessionCleanupFacts,
    SessionCleanupRevocation, SessionFailure, SessionIssue, SessionIssuer, SessionRotation,
    SessionRotator, SessionVerifierHash, TenancyFailure, UserSessionInvalidator,
    ViewProjectOperationalStatus, authorize_organization_member, authorize_organization_owner,
    authorize_platform_administrator, authorize_project, authorize_project_as_admin,
    decide_session_cleanup, recheck_project,
};
use linex_domain::{
    AdministrativeReason, CorrelationId, DisplayName, GitHubLogin, GitHubUserId,
    IdempotencyRecordId, MembershipId, NormalizedEmail, OAuthAttemptId, OrganizationId,
    OrganizationName, OrganizationRole, OrganizationState, ProjectId, ProjectRole,
    ProjectRoleAssignmentId, Revision, SessionId, UserId, UserState, VerifiedEmail,
    VerifiedEmailSnapshot, VerifiedEmailStatus,
};
use sqlx::{
    Connection, Executor, PgConnection, SqlSafeStr,
    migrate::{Migrate, Migration, MigrationType, Migrator},
};

use crate::{
    ConnectionSecurity, MigrationDatabaseOptions, PersistenceErrorKind, PostgresMigrator,
    PostgresPersistence, ReadinessState, RuntimeDatabaseOptions, RuntimePoolConfig, SessionPolicy,
    compatibility::verify_history,
    context::{
        begin_test_context, begin_test_identity_context, install_active_tenant_barrier,
        install_organization_lock_barrier, install_user_lock_barrier, lock_user_state,
    },
    migrations::{MAX_SCHEMA_VERSION, embedded_migrator},
    session::{
        purge_expired_sessions_in_transaction, purge_expired_sessions_with_raw_limit_for_test,
        revoke_all_for_user_in_transaction, revoke_current_in_transaction,
    },
    tenancy::{purge_expired_organization_idempotency, purge_expired_platform_idempotency},
};

#[test]
fn connection_options_are_redacted_and_endpoint_comparison_is_driver_parsed() {
    let runtime_url =
        "postgresql://runtime:synthetic-runtime-canary@localhost:5432/linex?sslmode=disable"; // ggignore
    let migration_url =
        "postgresql://migration:synthetic-migration-canary@localhost:5432/linex?sslmode=disable"; // ggignore
    let runtime = RuntimeDatabaseOptions::parse(runtime_url, ConnectionSecurity::Local).unwrap();
    let migration =
        MigrationDatabaseOptions::parse(migration_url, ConnectionSecurity::Local).unwrap();
    let runtime_debug = format!("{runtime:?}");
    let migration_debug = format!("{migration:?}");
    assert!(!runtime_debug.contains("synthetic"));
    assert!(!migration_debug.contains("synthetic"));
    assert!(runtime.same_endpoint(&migration));
}

#[test]
fn production_options_force_driver_verify_full() {
    let runtime = RuntimeDatabaseOptions::parse(
        "postgresql://runtime:synthetic@database.invalid/linex?sslmode=disable",
        ConnectionSecurity::Production,
    )
    .unwrap();
    let migration = MigrationDatabaseOptions::parse(
        "postgresql://migration:synthetic@database.invalid/linex?sslmode=disable",
        ConnectionSecurity::Production,
    )
    .unwrap();
    assert!(matches!(
        runtime.connect().get_ssl_mode(),
        sqlx::postgres::PgSslMode::VerifyFull
    ));
    assert!(matches!(
        migration.connect().get_ssl_mode(),
        sqlx::postgres::PgSslMode::VerifyFull
    ));
}

#[test]
fn option_failures_and_persistence_errors_are_value_free() {
    let canary = "synthetic-secret-host-canary";
    let error = RuntimeDatabaseOptions::parse(canary, ConnectionSecurity::Production).unwrap_err();
    for rendered in [format!("{error}"), format!("{error:?}")] {
        assert!(!rendered.contains(canary));
        assert!(!rendered.contains("URL"));
    }
}

fn required_test_url(name: &str) -> String {
    std::env::var(name)
        .unwrap_or_else(|_| panic!("{name} must be supplied by the PostgreSQL harness"))
}

fn runtime_options(url: &str) -> RuntimeDatabaseOptions {
    RuntimeDatabaseOptions::parse(url, ConnectionSecurity::Production).unwrap()
}

fn migration_options(url: &str) -> MigrationDatabaseOptions {
    MigrationDatabaseOptions::parse(url, ConnectionSecurity::Production).unwrap()
}

async fn migration_connection(url: &str) -> PgConnection {
    PgConnection::connect_with(migration_options(url).connect())
        .await
        .expect("synthetic migration connection must succeed")
}

async fn install_platform_test_context(
    connection: &mut PgConnection,
    mode: &'static str,
    organization_id: String,
    administrator_id: UserId,
) {
    sqlx::query(
        "SELECT \
            pg_catalog.set_config('linex.context_mode', $1, false), \
            pg_catalog.set_config('linex.organization_id', $2, false), \
            pg_catalog.set_config('linex.user_id', '', false), \
            pg_catalog.set_config('linex.system_actor', '', false), \
            pg_catalog.set_config('linex.platform_admin_id', $3, false), \
            pg_catalog.set_config('linex.correlation_id', $4, false), \
            pg_catalog.set_config('linex.bootstrap_operation', '', false), \
            pg_catalog.set_config('linex.eligible_email', '', false)",
    )
    .bind(mode)
    .bind(organization_id)
    .bind(administrator_id.to_string())
    .bind(CorrelationId::generate().to_string())
    .execute(connection)
    .await
    .unwrap();
}

async fn reset_schema(url: &str) {
    let mut connection = migration_connection(url).await;
    connection
        .execute("DROP SCHEMA IF EXISTS linex CASCADE")
        .await
        .expect("migration owner must reset its exact disposable schema");
}

async fn migrate(runtime_url: &str, migration_url: &str) {
    PostgresMigrator::new(
        migration_options(migration_url),
        runtime_options(runtime_url),
    )
    .migrate()
    .await
    .expect("migration must succeed");
}

const ABANDONED_83647B5_CHECKSUMS: [&str; 8] = [
    "127611e3d2c0f085ab380de5c00c1ab8c1cbb937754026b951e09b441e7ce7c56220f439707f27f99c4df2f85c8e2efb",
    "9d86200c98bae16e33737c87d1fbace0c10202b31ef9fdb9259cd482a69edef356b96e0f91b13dbd1b1f3937141ca924",
    "77231ea9ae3160a549ca31b93b8696fa727522b1b0611ad23fc4e96cf42156e270c57e267a07a0d3285206f8e0193ca4",
    "0914ead198accb5c7cf51cfd0aaf34e359bf81ce2a3a06673967ce7a3af45fad33f047b3a12842d69e8cddc3c17b32b9",
    "19cbb9c6c017f62c8c9c44a02529eb7cbec46c014f0e6944564967968631c615904b9fae6bb070641975d628a108c18b",
    "944a58ba4f35e91db61477bc1a9b98789156df061710bc274b7fd7528737b9028d010a3fc7a096558d4704f49e439ea7",
    "b99c0515fb4242c2013d8cfeb43e613bb7ec234afe758bc8b2a86e88d858f996ca5e49f1b320084838b4f7262d3ffa46",
    "7eb9a672d65ef6d239ffd69365e7c911e4dbaa36b7a23315e3b1adbcbd0584013f7e80a3fdc81d995f88b3d2361b3cc5",
];

async fn install_abandoned_history_prefix(connection: &mut PgConnection, through: usize) {
    sqlx::query("DELETE FROM linex._sqlx_migrations WHERE version > $1")
        .bind(i64::try_from(through).expect("test prefix is bounded to eight migrations"))
        .execute(&mut *connection)
        .await
        .unwrap();
    for (index, checksum) in ABANDONED_83647B5_CHECKSUMS.iter().take(through).enumerate() {
        let affected = sqlx::query(
            "UPDATE linex._sqlx_migrations \
             SET checksum = pg_catalog.decode($1, 'hex') WHERE version = $2",
        )
        .bind(checksum)
        .bind(i64::try_from(index + 1).expect("test history is bounded to eight entries"))
        .execute(&mut *connection)
        .await
        .unwrap();
        assert_eq!(affected.rows_affected(), 1);
    }
}

async fn migration_history(connection: &mut PgConnection) -> Vec<(i64, bool, String)> {
    sqlx::query_as(
        "SELECT version, success, pg_catalog.encode(checksum, 'hex') \
         FROM linex._sqlx_migrations ORDER BY version",
    )
    .fetch_all(connection)
    .await
    .unwrap()
}

fn provider_identity(
    github_user_id: i64,
    login: &str,
    email: Option<(&str, bool)>,
) -> NormalizedProviderIdentity {
    let emails = email.map_or_else(Vec::new, |(value, primary)| {
        vec![VerifiedEmail::new(value.to_owned(), primary).unwrap()]
    });
    NormalizedProviderIdentity {
        github_user_id: GitHubUserId::new(github_user_id).unwrap(),
        login: GitHubLogin::new(login.to_owned()).unwrap(),
        display_name: DisplayName::new("Synthetic Person").unwrap(),
        verified_emails: VerifiedEmailSnapshot::new(emails).unwrap(),
    }
}

const fn test_idempotency(value: u8) -> IdempotencyInput {
    IdempotencyInput {
        key_hash: [value; 32],
        request_fingerprint: [value.wrapping_add(1); 32],
    }
}

async fn assert_user_suspension_serializes_after_role_operation<T>(
    persistence: Arc<PostgresPersistence>,
    global_admin: PlatformAdminContext,
    reason: AdministrativeReason,
    actor: UserId,
    actor_revision: Revision,
    operation: impl Future<Output = Result<T, TenancyFailure>> + Send + 'static,
) -> (T, Revision)
where
    T: Send + 'static,
{
    let (entered, release) = install_active_tenant_barrier(actor);
    let operation = tokio::spawn(operation);
    tokio::time::timeout(Duration::from_secs(5), entered.wait())
        .await
        .expect("protected role operation must reach the post-user-lock barrier");

    let suspension_started = Arc::new(tokio::sync::Barrier::new(2));
    let suspension = {
        let persistence = Arc::clone(&persistence);
        let reason = reason.clone();
        let started = Arc::clone(&suspension_started);
        tokio::spawn(async move {
            started.wait().await;
            persistence
                .transition_user(
                    global_admin,
                    &reason,
                    actor,
                    actor_revision,
                    UserState::Suspended,
                    &[10_001],
                )
                .await
        })
    };
    suspension_started.wait().await;
    let mut suspension = suspension;
    assert!(
        tokio::time::timeout(Duration::from_millis(250), &mut suspension)
            .await
            .is_err(),
        "suspension must wait for the protected role transaction's actor lock"
    );

    release.wait().await;
    let result = operation
        .await
        .expect("protected role operation task must not panic")
        .expect("protected role operation must commit before suspension");
    let suspended = suspension
        .await
        .expect("suspension task must not panic")
        .expect("suspension must commit after the protected role operation");
    let active = persistence
        .transition_user(
            global_admin,
            &reason,
            actor,
            suspended.revision,
            UserState::Active,
            &[10_001],
        )
        .await
        .expect("test actor must be reactivated for the next race");
    (result, active.revision)
}

#[derive(Default)]
struct FakeDelayedMergeConsumer {
    effects: usize,
    audited_forbidden: usize,
}

impl FakeDelayedMergeConsumer {
    fn consume(
        &mut self,
        authorization: Result<RecheckedAuthorization<RequestMerge>, TenancyFailure>,
    ) {
        match authorization {
            Ok(_) => self.effects += 1,
            Err(TenancyFailure::Forbidden) => self.audited_forbidden += 1,
            Err(error) => panic!("unexpected delayed authorization outcome: {error:?}"),
        }
    }
}

async fn insert_expired_platform_idempotency_backlog(
    persistence: &PostgresPersistence,
    actor: UserId,
) {
    let mut transaction = begin_test_context(
        persistence.test_pool(),
        "platform_global",
        String::new(),
        String::new(),
        "",
        actor.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    for index in 0_u16..1_001 {
        let mut key_hash = [0xE1; 32];
        key_hash[..2].copy_from_slice(&index.to_be_bytes());
        sqlx::query(
            "INSERT INTO linex.platform_idempotency_records (\
                id, actor_user_id, operation, key_hash, request_fingerprint, response_status, \
                response_body, created_at, expires_at\
             ) VALUES ($1, $2, 'organization.create', $3, $4, 201, '{}'::jsonb, \
                transaction_timestamp() - interval '72 hours', \
                transaction_timestamp() - interval '48 hours')",
        )
        .bind(IdempotencyRecordId::generate().as_uuid())
        .bind(actor.as_uuid())
        .bind(key_hash.as_slice())
        .bind([0xE2_u8; 32].as_slice())
        .execute(&mut *transaction)
        .await
        .unwrap();
    }
    transaction.commit().await.unwrap();
}

async fn insert_expired_organization_idempotency_backlog(
    persistence: &PostgresPersistence,
    organization_id: OrganizationId,
    actor: UserId,
) {
    let mut transaction = begin_test_context(
        persistence.test_pool(),
        "platform_organization",
        organization_id.to_string(),
        String::new(),
        "",
        actor.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    for index in 0_u16..1_001 {
        let mut key_hash = [0xE3; 32];
        key_hash[..2].copy_from_slice(&index.to_be_bytes());
        sqlx::query(
            "INSERT INTO linex.organization_idempotency_records (\
                id, organization_id, actor_user_id, operation, key_hash, request_fingerprint, \
                response_status, response_body, created_at, expires_at\
             ) VALUES ($1, $2, $3, 'membership.add', $4, $5, 201, '{}'::jsonb, \
                transaction_timestamp() - interval '72 hours', \
                transaction_timestamp() - interval '48 hours')",
        )
        .bind(IdempotencyRecordId::generate().as_uuid())
        .bind(organization_id.as_uuid())
        .bind(actor.as_uuid())
        .bind(key_hash.as_slice())
        .bind([0xE4_u8; 32].as_slice())
        .execute(&mut *transaction)
        .await
        .unwrap();
    }
    transaction.commit().await.unwrap();
}

struct RoleRaceStateExpectation<'a> {
    membership_role: Option<OrganizationRole>,
    user_state: UserState,
    assignment_role: Option<ProjectRole>,
    idempotency_present: bool,
    authorization_generation: i64,
    audit: &'a [(&'a str, uuid::Uuid, i64)],
}

#[allow(clippy::too_many_arguments)]
async fn assert_role_race_state(
    migration_url: &str,
    organization_id: OrganizationId,
    actor: UserId,
    membership_id: MembershipId,
    user_id: UserId,
    assignment_id: ProjectRoleAssignmentId,
    key_hash: &[u8; 32],
    expected: RoleRaceStateExpectation<'_>,
) {
    let mut connection = migration_connection(migration_url).await;
    install_platform_test_context(
        &mut connection,
        "platform_organization",
        organization_id.to_string(),
        actor,
    )
    .await;
    let membership_role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM linex.organization_memberships \
         WHERE organization_id = $1 AND id = $2",
    )
    .bind(organization_id.as_uuid())
    .bind(membership_id.as_uuid())
    .fetch_optional(&mut connection)
    .await
    .unwrap();
    assert_eq!(
        membership_role.as_deref(),
        expected.membership_role.map(OrganizationRole::as_str)
    );
    let user_state: String =
        sqlx::query_scalar("SELECT lifecycle_state FROM linex.users WHERE id = $1")
            .bind(user_id.as_uuid())
            .fetch_one(&mut connection)
            .await
            .unwrap();
    assert_eq!(user_state, expected.user_state.as_str());
    let assignment: Option<(String, i64)> = sqlx::query_as(
        "SELECT role, revision FROM linex.project_role_assignments \
         WHERE organization_id = $1 AND id = $2",
    )
    .bind(organization_id.as_uuid())
    .bind(assignment_id.as_uuid())
    .fetch_optional(&mut connection)
    .await
    .unwrap();
    assert_eq!(
        assignment,
        expected
            .assignment_role
            .map(|role| (role.as_str().to_owned(), 1))
    );
    let replay: Option<(i16, String)> = sqlx::query_as(
        "SELECT response_status, response_body->>'id' \
         FROM linex.organization_idempotency_records \
         WHERE organization_id = $1 AND actor_user_id = $2 \
           AND operation = 'project_role.add.owner' AND key_hash = $3",
    )
    .bind(organization_id.as_uuid())
    .bind(actor.as_uuid())
    .bind(key_hash.as_slice())
    .fetch_optional(&mut connection)
    .await
    .unwrap();
    assert_eq!(
        replay,
        expected
            .idempotency_present
            .then(|| (201, assignment_id.to_string()))
    );
    let generation: i64 = sqlx::query_scalar(
        "SELECT authorization_generation FROM linex.organizations WHERE id = $1",
    )
    .bind(organization_id.as_uuid())
    .fetch_one(&mut connection)
    .await
    .unwrap();
    assert_eq!(generation, expected.authorization_generation);
    let mut audit_check = connection.begin().await.unwrap();
    sqlx::query("ALTER TABLE linex.audit_events DISABLE ROW LEVEL SECURITY")
        .execute(&mut *audit_check)
        .await
        .unwrap();
    let mut audit_counts = Vec::with_capacity(expected.audit.len());
    for (action, target_id, _) in expected.audit {
        audit_counts.push(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM linex.audit_events WHERE action = $1 AND target_id = $2",
            )
            .bind(action)
            .bind(target_id)
            .fetch_one(&mut *audit_check)
            .await
            .unwrap(),
        );
    }
    audit_check.rollback().await.unwrap();
    for ((action, _, expected_count), count) in expected.audit.iter().zip(audit_counts) {
        assert_eq!(count, *expected_count, "audit action {action}");
    }
}

async fn organization_generation(
    migration_url: &str,
    organization_id: OrganizationId,
    administrator_id: UserId,
) -> i64 {
    let mut connection = migration_connection(migration_url).await;
    install_platform_test_context(
        &mut connection,
        "platform_organization",
        organization_id.to_string(),
        administrator_id,
    )
    .await;
    sqlx::query_scalar("SELECT authorization_generation FROM linex.organizations WHERE id = $1")
        .bind(organization_id.as_uuid())
        .fetch_one(&mut connection)
        .await
        .unwrap()
}

async fn create_role_race_member(
    persistence: &PostgresPersistence,
    owner: OrganizationOwnerContext,
    github_user_id: i64,
    login: &str,
    email: &str,
    idempotency_byte: u8,
) -> (UserId, MembershipRecord) {
    let identity = persistence
        .resolve_and_refresh(provider_identity(
            github_user_id,
            login,
            Some((email, true)),
        ))
        .await
        .unwrap();
    let membership = persistence
        .add_membership_as_owner(
            owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new(email).unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(idempotency_byte),
            },
        )
        .await
        .unwrap()
        .membership;
    (identity.user_id, membership)
}

fn custom_migrator(schema: &'static str, table: &'static str, sql: &'static str) -> Migrator {
    let mut migrator = Migrator::with_migrations(vec![Migration::new(
        1,
        Cow::Borrowed("synthetic integration migration"),
        MigrationType::Simple,
        sql.into_sql_str(),
        false,
    )]);
    migrator.create_schema(schema);
    migrator.dangerous_set_table_name(table);
    migrator
}

async fn assert_context_cleared(persistence: &PostgresPersistence) {
    let values = sqlx::query_as::<
        _,
        (
            String,
            String,
            String,
            String,
            String,
            String,
            String,
            String,
        ),
    >(
        "SELECT current_setting('linex.context_mode'), current_setting('linex.organization_id'), \
         current_setting('linex.user_id'), current_setting('linex.system_actor'), \
         current_setting('linex.platform_admin_id'), current_setting('linex.correlation_id'), \
         current_setting('linex.bootstrap_operation'), current_setting('linex.eligible_email')",
    )
    .fetch_one(persistence.test_pool())
    .await
    .unwrap();
    assert_eq!(
        values,
        (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        )
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
#[allow(
    clippy::too_many_lines,
    reason = "one enumerated entry point lets the harness prove nonzero database coverage"
)]
async fn postgres_m2_2_contract() {
    let runtime_url = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    let migration_url = required_test_url("LINEX_TEST_DATABASE_MIGRATION_URL");

    // Clean migration, idempotent rerun, and exact schema-v3 upgrade behavior.
    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
    migrate(&runtime_url, &migration_url).await;
    let persistence = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(1).unwrap(),
    )
    .unwrap();
    assert_eq!(persistence.readiness().await, ReadinessState::Ready);
    persistence.close().await;

    // Every exact current-baseline prefix must upgrade through the same
    // embedded forward-only path; no prefix needs history repair.
    for through in 1..MAX_SCHEMA_VERSION {
        reset_schema(&migration_url).await;
        let mut prefix_connection = migration_connection(&migration_url).await;
        embedded_migrator()
            .run_to(through, &mut prefix_connection)
            .await
            .unwrap();
        drop(prefix_connection);
        migrate(&runtime_url, &migration_url).await;
        let mut upgraded_connection = migration_connection(&migration_url).await;
        let upgraded_versions: Vec<i64> =
            sqlx::query_scalar("SELECT version FROM linex._sqlx_migrations ORDER BY version")
                .fetch_all(&mut upgraded_connection)
                .await
                .unwrap();
        assert_eq!(
            upgraded_versions,
            (1..=MAX_SCHEMA_VERSION).collect::<Vec<_>>()
        );
    }

    // Every distinguishable valid prefix from the abandoned 83647b5 history
    // receives the one scoped reset classification before SQLx can apply a
    // migration. The two unchanged prefixes remain valid current prefixes.
    for through in 3..=8 {
        reset_schema(&migration_url).await;
        migrate(&runtime_url, &migration_url).await;
        let mut connection = migration_connection(&migration_url).await;
        install_abandoned_history_prefix(&mut connection, through).await;
        let before = migration_history(&mut connection).await;
        drop(connection);

        let error = PostgresMigrator::new(
            migration_options(&migration_url),
            runtime_options(&runtime_url),
        )
        .migrate()
        .await
        .unwrap_err();
        assert_eq!(
            error.kind(),
            PersistenceErrorKind::AbandonedMigrationHistory
        );

        let mut connection = migration_connection(&migration_url).await;
        assert_eq!(migration_history(&mut connection).await, before);
    }

    // The preflight waits on SQLx's database advisory lock and observes the
    // history only after it owns that lock. This prevents two cooperating
    // migrators from classifying or applying against different snapshots.
    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
    let mut lock_holder = migration_connection(&migration_url).await;
    install_abandoned_history_prefix(&mut lock_holder, 2).await;
    Migrate::lock(&mut lock_holder).await.unwrap();
    let locked_runtime_url = runtime_url.clone();
    let locked_migration_url = migration_url.clone();
    let waiting_migrator = tokio::spawn(async move {
        PostgresMigrator::new(
            migration_options(&locked_migration_url),
            runtime_options(&locked_runtime_url),
        )
        .migrate()
        .await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!waiting_migrator.is_finished());
    sqlx::query(
        "INSERT INTO linex._sqlx_migrations \
         (version, description, success, checksum, execution_time) \
         VALUES (3, 'github oauth identity', true, pg_catalog.decode($1, 'hex'), 0)",
    )
    .bind(ABANDONED_83647B5_CHECKSUMS[2])
    .execute(&mut lock_holder)
    .await
    .unwrap();
    Migrate::unlock(&mut lock_holder).await.unwrap();
    let error = waiting_migrator.await.unwrap().unwrap_err();
    assert_eq!(
        error.kind(),
        PersistenceErrorKind::AbandonedMigrationHistory
    );
    let locked_history = migration_history(&mut lock_holder).await;
    assert_eq!(locked_history.len(), 3);

    // Concurrent migrators serialize and independently reject the exact old
    // history without changing it.
    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
    let mut connection = migration_connection(&migration_url).await;
    install_abandoned_history_prefix(&mut connection, 8).await;
    let before = migration_history(&mut connection).await;
    drop(connection);
    let first = PostgresMigrator::new(
        migration_options(&migration_url),
        runtime_options(&runtime_url),
    );
    let second = PostgresMigrator::new(
        migration_options(&migration_url),
        runtime_options(&runtime_url),
    );
    let (first, second) = tokio::join!(first.migrate(), second.migrate());
    assert_eq!(
        first.unwrap_err().kind(),
        PersistenceErrorKind::AbandonedMigrationHistory
    );
    assert_eq!(
        second.unwrap_err().kind(),
        PersistenceErrorKind::AbandonedMigrationHistory
    );
    let mut connection = migration_connection(&migration_url).await;
    assert_eq!(migration_history(&mut connection).await, before);

    // Reordering an otherwise exact abandoned history makes it nonexact and
    // therefore generic. The preflight observes installation order rather
    // than normalizing rows back into version order.
    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
    let mut connection = migration_connection(&migration_url).await;
    install_abandoned_history_prefix(&mut connection, 8).await;
    sqlx::query(
        "UPDATE linex._sqlx_migrations \
         SET installed_on = clock_timestamp() + interval '1 day' WHERE version = 3",
    )
    .execute(&mut connection)
    .await
    .unwrap();
    drop(connection);
    let error = PostgresMigrator::new(
        migration_options(&migration_url),
        runtime_options(&runtime_url),
    )
    .migrate()
    .await
    .unwrap_err();
    assert_eq!(error.kind(), PersistenceErrorKind::MigrationFailed);

    reset_schema(&migration_url).await;
    let mut migration = migration_connection(&migration_url).await;
    embedded_migrator().run_to(3, &mut migration).await.unwrap();
    let versions: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM linex._sqlx_migrations ORDER BY version")
            .fetch_all(&mut migration)
            .await
            .unwrap();
    assert_eq!(versions, [1, 2, 3]);
    let upgrade_user = UserId::generate();
    let upgrade_session = SessionId::generate();
    sqlx::query("INSERT INTO linex.users (id, created_at) VALUES ($1, transaction_timestamp())")
        .bind(upgrade_user.as_uuid())
        .execute(&mut migration)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO linex.sessions (\
            id, user_id, verifier_hash, created_at, last_seen_at, \
            inactivity_expires_at, absolute_expires_at\
         ) VALUES ($1, $2, $3, transaction_timestamp(), transaction_timestamp(), \
            transaction_timestamp() + interval '7 days', \
            transaction_timestamp() + interval '30 days')",
    )
    .bind(upgrade_session.as_uuid())
    .bind(upgrade_user.as_uuid())
    .bind([0x4D_u8; 32].as_slice())
    .execute(&mut migration)
    .await
    .unwrap();
    drop(migration);
    let pending = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(1).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        pending.readiness().await,
        ReadinessState::NotReady(_)
    ));
    pending.close().await;
    migrate(&runtime_url, &migration_url).await;
    let mut migration = migration_connection(&migration_url).await;
    let upgraded: (bool, Option<String>, bool, bool) = sqlx::query_as(
        "SELECT revoked_at IS NOT NULL, revocation_reason, \
            inactivity_timeout_seconds IS NULL, csrf_token IS NULL \
         FROM linex.sessions WHERE id = $1",
    )
    .bind(upgrade_session.as_uuid())
    .fetch_one(&mut migration)
    .await
    .unwrap();
    assert_eq!(
        upgraded,
        (true, Some("schema_upgrade".to_owned()), true, true)
    );

    // Version 5 intentionally remains an occupied no-op in the unreleased
    // rewrite. After the remaining versions install, Rust-owned bounded
    // cleanup must retain a live rotation ancestor for logout traversal.
    drop(migration);
    reset_schema(&migration_url).await;
    let mut migration = migration_connection(&migration_url).await;
    embedded_migrator().run_to(4, &mut migration).await.unwrap();
    let versions: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM linex._sqlx_migrations ORDER BY version")
            .fetch_all(&mut migration)
            .await
            .unwrap();
    assert_eq!(versions, [1, 2, 3, 4]);
    let lineage_user = UserId::generate();
    let lineage_ancestor = SessionId::generate();
    let lineage_replacement = SessionId::generate();
    let shared_absolute: time::OffsetDateTime =
        sqlx::query_scalar("SELECT clock_timestamp() + interval '29 days'")
            .fetch_one(&mut migration)
            .await
            .unwrap();
    sqlx::query("INSERT INTO linex.users (id, created_at) VALUES ($1, clock_timestamp())")
        .bind(lineage_user.as_uuid())
        .execute(&mut migration)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO linex.sessions (\
            id, user_id, verifier_hash, created_at, last_seen_at, \
            inactivity_expires_at, absolute_expires_at, inactivity_timeout_seconds, csrf_token\
         ) VALUES ($1, $2, $3, clock_timestamp() - interval '30 minutes', \
            clock_timestamp() - interval '30 minutes', \
            clock_timestamp() + interval '6 days', $4, 604800, $5)",
    )
    .bind(lineage_replacement.as_uuid())
    .bind(lineage_user.as_uuid())
    .bind([0x41_u8; 32].as_slice())
    .bind(shared_absolute)
    .bind([0x42_u8; 32].as_slice())
    .execute(&mut migration)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO linex.sessions (\
            id, user_id, verifier_hash, created_at, last_seen_at, \
            inactivity_expires_at, absolute_expires_at, revoked_at, \
            inactivity_timeout_seconds, csrf_token, revocation_reason, replaced_by_session_id\
         ) VALUES ($1, $2, $3, clock_timestamp() - interval '1 hour', \
            clock_timestamp() - interval '1 hour', \
            clock_timestamp() + interval '6 days', $4, \
            clock_timestamp() - interval '30 minutes', 604800, $5, 'rotation', $6)",
    )
    .bind(lineage_ancestor.as_uuid())
    .bind(lineage_user.as_uuid())
    .bind([0x43_u8; 32].as_slice())
    .bind(shared_absolute)
    .bind([0x44_u8; 32].as_slice())
    .bind(lineage_replacement.as_uuid())
    .execute(&mut migration)
    .await
    .unwrap();
    drop(migration);
    migrate(&runtime_url, &migration_url).await;
    let cleanup_persistence = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(1).unwrap(),
    )
    .unwrap();
    let mut cleanup =
        begin_test_identity_context(cleanup_persistence.test_pool(), "session_protocol")
            .await
            .unwrap();
    purge_expired_sessions_in_transaction(&mut cleanup, CleanupBatchSize::STANDARD)
        .await
        .unwrap();
    cleanup.commit().await.unwrap();
    cleanup_persistence.close().await;
    let mut migration = migration_connection(&migration_url).await;
    let retained_lineage: i64 =
        sqlx::query_scalar("SELECT count(*) FROM linex.sessions WHERE id = $1")
            .bind(lineage_ancestor.as_uuid())
            .fetch_one(&mut migration)
            .await
            .unwrap();
    assert_eq!(retained_lineage, 1);

    // Role ownership and effective least privilege.
    let same_identity_error = PostgresMigrator::new(
        migration_options(&migration_url),
        runtime_options(&migration_url),
    )
    .migrate()
    .await
    .unwrap_err();
    assert_eq!(
        same_identity_error.kind(),
        PersistenceErrorKind::InsecureRole
    );

    let mut migration = migration_connection(&migration_url).await;
    let owners_are_migration: bool = sqlx::query_scalar(
        "SELECT bool_and(pg_catalog.pg_get_userbyid(class.relowner) = current_user) \
         FROM pg_catalog.pg_class class JOIN pg_catalog.pg_namespace namespace \
         ON namespace.oid = class.relnamespace WHERE namespace.nspname = 'linex'",
    )
    .fetch_one(&mut migration)
    .await
    .unwrap();
    assert!(owners_are_migration);

    let mut runtime = PgConnection::connect_with(runtime_options(&runtime_url).connect())
        .await
        .unwrap();
    let roles_are_distinct: bool = sqlx::query_scalar(
        "SELECT current_user <> (SELECT pg_catalog.pg_get_userbyid(nspowner) \
         FROM pg_catalog.pg_namespace WHERE nspname = 'linex')",
    )
    .fetch_one(&mut runtime)
    .await
    .unwrap();
    assert!(roles_are_distinct);
    let runtime_attributes = sqlx::query_as::<_, (bool, bool, bool, bool, bool, bool, bool)>(
        "SELECT rolcanlogin, rolsuper, rolcreatedb, rolcreaterole, rolreplication, \
         rolbypassrls, rolinherit FROM pg_catalog.pg_roles WHERE rolname = current_user",
    )
    .fetch_one(&mut runtime)
    .await
    .unwrap();
    assert_eq!(
        runtime_attributes,
        (true, false, false, false, false, false, true)
    );
    for forbidden in [
        "CREATE TABLE linex.forbidden(value integer)",
        "ALTER TABLE linex.organizations ADD COLUMN forbidden integer",
        "DROP TABLE linex.organizations",
        "TRUNCATE TABLE linex.organizations",
        "ALTER TABLE linex.organizations DISABLE ROW LEVEL SECURITY",
        "CREATE ROLE linex_forbidden",
        "CREATE DATABASE linex_forbidden",
        "SET ROLE linex_runtime",
    ] {
        assert!(
            runtime.execute(forbidden).await.is_err(),
            "runtime unexpectedly executed {forbidden}"
        );
    }
    let migration_role: String = sqlx::query_scalar("SELECT current_user::text")
        .fetch_one(&mut migration)
        .await
        .unwrap();
    assert!(
        sqlx::query("SELECT pg_catalog.set_config('role', $1, false)")
            .bind(migration_role)
            .execute(&mut runtime)
            .await
            .is_err()
    );

    // Global pre-auth identity, one-time protocol, and minimal session behavior.
    let auth_persistence = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(4).unwrap(),
    )
    .unwrap();
    let (first, concurrent) = tokio::join!(
        auth_persistence.resolve_and_refresh(provider_identity(
            4_242_424,
            "first-login",
            Some(("First@EXAMPLE.invalid", true)),
        )),
        auth_persistence.resolve_and_refresh(provider_identity(
            4_242_424,
            "concurrent-login",
            Some(("first@example.invalid", true)),
        )),
    );
    let first = first.unwrap();
    let concurrent = concurrent.unwrap();
    assert_eq!(first.user_id, concurrent.user_id);
    let mut identity_context =
        begin_test_identity_context(auth_persistence.test_pool(), "identity_refresh")
            .await
            .unwrap();
    let identity_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM linex.github_identities WHERE github_user_id = 4242424",
    )
    .fetch_one(&mut *identity_context)
    .await
    .unwrap();
    assert_eq!(identity_count, 1);
    identity_context.commit().await.unwrap();

    let refreshed = auth_persistence
        .resolve_and_refresh(provider_identity(
            4_242_424,
            "renamed-login",
            Some(("Renamed@BÜCHER.example", true)),
        ))
        .await
        .unwrap();
    assert_eq!(refreshed.user_id, first.user_id);
    let snapshot: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT original_email, normalized_email, is_primary \
         FROM linex.github_verified_emails WHERE user_id = $1",
    )
    .bind(first.user_id.as_uuid())
    .fetch_all(&mut migration)
    .await
    .unwrap();
    assert_eq!(
        snapshot,
        vec![(
            "Renamed@BÜCHER.example".to_owned(),
            "renamed@xn--bcher-kva.example".to_owned(),
            true,
        )]
    );
    let missing = auth_persistence
        .resolve_and_refresh(provider_identity(4_242_424, "renamed-again", None))
        .await
        .unwrap();
    assert_eq!(missing.verified_email_status, VerifiedEmailStatus::Missing);
    let email_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM linex.github_verified_emails WHERE user_id = $1")
            .bind(first.user_id.as_uuid())
            .fetch_one(&mut migration)
            .await
            .unwrap();
    assert_eq!(email_count, 0);
    let attempt_id = OAuthAttemptId::generate();
    OAuthAttemptStore::create(
        &auth_persistence,
        OAuthAttemptCreate {
            id: attempt_id,
            state_hash: [0x11; 32],
            browser_binding_hash: [0x22; 32],
            pkce_verifier: ProtocolSecret::new(vec![b'A'; 43]),
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        auth_persistence.claim([0x11; 32], [0x23; 32]).await,
        Err(linex_application::AuthFailure::InvalidFlow)
    ));
    let claim = auth_persistence
        .claim([0x11; 32], [0x22; 32])
        .await
        .unwrap();
    assert_eq!(claim.id, attempt_id);
    assert_eq!(claim.pkce_verifier.expose(), &[b'A'; 43]);
    assert!(
        auth_persistence
            .claim([0x11; 32], [0x22; 32])
            .await
            .is_err()
    );
    let mut oauth_context =
        begin_test_identity_context(auth_persistence.test_pool(), "oauth_protocol")
            .await
            .unwrap();
    let secrets_cleared: bool = sqlx::query_scalar(
        "SELECT state_hash IS NULL AND browser_binding_hash IS NULL AND pkce_verifier IS NULL \
         FROM linex.oauth_authorization_attempts WHERE id = $1",
    )
    .bind(attempt_id.as_uuid())
    .fetch_one(&mut *oauth_context)
    .await
    .unwrap();
    assert!(secrets_cleared);
    oauth_context.commit().await.unwrap();
    auth_persistence
        .finalize_failure(OAuthFailureFinalization {
            attempt_id,
            outcome: OAuthCompletionOutcome::InvalidFlow,
            completion_verifier_hash: [0x54; 32],
            request_id: CorrelationId::generate(),
        })
        .await
        .unwrap();

    let expired_attempt_id = OAuthAttemptId::generate();
    OAuthAttemptStore::create(
        &auth_persistence,
        OAuthAttemptCreate {
            id: expired_attempt_id,
            state_hash: [0x33; 32],
            browser_binding_hash: [0x44; 32],
            pkce_verifier: ProtocolSecret::new(vec![b'B'; 43]),
        },
    )
    .await
    .unwrap();
    let mut oauth_context =
        begin_test_identity_context(auth_persistence.test_pool(), "oauth_protocol")
            .await
            .unwrap();
    sqlx::query(
        "UPDATE linex.oauth_authorization_attempts \
         SET created_at = transaction_timestamp() - interval '11 minutes', \
             expires_at = transaction_timestamp() - interval '1 minute' WHERE id = $1",
    )
    .bind(expired_attempt_id.as_uuid())
    .execute(&mut *oauth_context)
    .await
    .unwrap();
    oauth_context.commit().await.unwrap();
    assert!(
        auth_persistence
            .claim([0x33; 32], [0x44; 32])
            .await
            .is_err()
    );
    let purge_trigger_id = OAuthAttemptId::generate();
    OAuthAttemptStore::create(
        &auth_persistence,
        OAuthAttemptCreate {
            id: purge_trigger_id,
            state_hash: [0x35; 32],
            browser_binding_hash: [0x46; 32],
            pkce_verifier: ProtocolSecret::new(vec![b'C'; 43]),
        },
    )
    .await
    .unwrap();
    let mut oauth_context =
        begin_test_identity_context(auth_persistence.test_pool(), "oauth_protocol")
            .await
            .unwrap();
    let expired_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM linex.oauth_authorization_attempts WHERE id = $1")
            .bind(expired_attempt_id.as_uuid())
            .fetch_one(&mut *oauth_context)
            .await
            .unwrap();
    assert_eq!(expired_count, 0);
    oauth_context.commit().await.unwrap();

    let completion_hash = [0x55; 32];
    OAuthCompletionStore::create(
        &auth_persistence,
        completion_hash,
        OAuthCompletionOutcome::Authenticated,
        CorrelationId::generate(),
    )
    .await
    .unwrap();
    let completion = auth_persistence.consume(completion_hash).await.unwrap();
    assert_eq!(completion.outcome, OAuthCompletionOutcome::Authenticated);
    assert!(auth_persistence.consume(completion_hash).await.is_err());

    let retry_completion_hash = [0x56; 32];
    OAuthCompletionStore::create(
        &auth_persistence,
        retry_completion_hash,
        OAuthCompletionOutcome::RateLimited(RetryAfterSeconds::new(37).unwrap()),
        CorrelationId::generate(),
    )
    .await
    .unwrap();
    assert_eq!(
        auth_persistence
            .consume(retry_completion_hash)
            .await
            .unwrap()
            .outcome,
        OAuthCompletionOutcome::RateLimited(RetryAfterSeconds::new(37).unwrap())
    );

    for _ in 0..10 {
        auth_persistence.check("192.0.2.81", "start").await.unwrap();
    }
    let retry_after = match auth_persistence.check("192.0.2.81", "start").await {
        Err(linex_application::AuthFailure::RateLimited(value)) => value,
        other => panic!("eleventh start request must be rate limited: {other:?}"),
    };
    assert!((1..=600).contains(&retry_after.get()));

    // The App-only ingress budget is shared across independent runtime pools,
    // separate from OAuth and from other clients. No process-local admission.
    let webhook_replica = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(1).unwrap(),
    )
    .unwrap();
    for _ in 0..300 {
        let (first, second) = tokio::join!(
            auth_persistence.check("192.0.2.82", "github_webhook"),
            webhook_replica.check("192.0.2.82", "github_webhook"),
        );
        first.unwrap();
        second.unwrap();
    }
    for replica in [&auth_persistence, &webhook_replica] {
        match replica.check("192.0.2.82", "github_webhook").await {
            Err(linex_application::AuthFailure::RateLimited(retry)) => {
                assert!((1..=600).contains(&retry.get()));
            }
            other => panic!("shared webhook budget must be exhausted: {other:?}"),
        }
    }
    webhook_replica
        .check("192.0.2.83", "github_webhook")
        .await
        .unwrap();
    webhook_replica.check("192.0.2.82", "start").await.unwrap();
    assert_eq!(
        webhook_replica.check("192.0.2.82", "unknown").await,
        Err(linex_application::AuthFailure::Internal)
    );
    webhook_replica.close().await;

    let prior_session_hash = [0x61; 32];
    let constrained_session = auth_persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new(prior_session_hash),
            csrf_token: CsrfToken::new([0x62; 32]),
        })
        .await
        .unwrap();
    for invalid_update in [
        "UPDATE linex.sessions SET csrf_token = decode('00', 'hex') WHERE id = $1",
        "UPDATE linex.sessions SET inactivity_timeout_seconds = 604801 WHERE id = $1",
        "UPDATE linex.sessions SET revoked_at = transaction_timestamp(), \
            revocation_reason = 'unknown' WHERE id = $1",
        "UPDATE linex.sessions SET revoked_at = transaction_timestamp(), \
            revocation_reason = 'rotation', replaced_by_session_id = id WHERE id = $1",
    ] {
        assert!(
            sqlx::query(invalid_update)
                .bind(constrained_session.id.as_uuid())
                .execute(&mut migration)
                .await
                .is_err(),
            "migration 4 accepted invalid session state: {invalid_update}"
        );
    }
    let mut missing_user_transaction =
        begin_test_identity_context(auth_persistence.test_pool(), "session_protocol")
            .await
            .unwrap();
    assert_eq!(
        lock_user_state(&mut missing_user_transaction, UserId::generate())
            .await
            .unwrap(),
        None
    );
    missing_user_transaction.rollback().await.unwrap();
    let successful_attempt_id = OAuthAttemptId::generate();
    OAuthAttemptStore::create(
        &auth_persistence,
        OAuthAttemptCreate {
            id: successful_attempt_id,
            state_hash: [0x71; 32],
            browser_binding_hash: [0x72; 32],
            pkce_verifier: ProtocolSecret::new(vec![b'D'; 43]),
        },
    )
    .await
    .unwrap();
    auth_persistence
        .claim([0x71; 32], [0x72; 32])
        .await
        .unwrap();
    let final_session_hash = [0x73; 32];
    let final_completion_hash = [0x74; 32];
    let finalized = auth_persistence
        .finalize_login(OAuthLoginFinalization {
            attempt_id: successful_attempt_id,
            user_id: first.user_id,
            session_id: SessionId::generate(),
            session_verifier_hash: SessionVerifierHash::new(final_session_hash),
            session_csrf_token: CsrfToken::new([0x63; 32]),
            previous_session_verifier_hash: Some(SessionVerifierHash::new(prior_session_hash)),
            completion_verifier_hash: final_completion_hash,
            request_id: CorrelationId::generate(),
        })
        .await
        .unwrap();
    assert_eq!(finalized.user_id, first.user_id);
    assert!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(prior_session_hash))
            .await
            .is_err()
    );
    assert_eq!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(final_session_hash))
            .await
            .unwrap()
            .user_id,
        first.user_id
    );
    assert_eq!(
        auth_persistence
            .consume(final_completion_hash)
            .await
            .unwrap()
            .outcome,
        OAuthCompletionOutcome::Authenticated
    );
    let mut oauth_context =
        begin_test_identity_context(auth_persistence.test_pool(), "oauth_protocol")
            .await
            .unwrap();
    let successful_attempt: (String, Option<uuid::Uuid>) = sqlx::query_as(
        "SELECT status, user_id FROM linex.oauth_authorization_attempts WHERE id = $1",
    )
    .bind(successful_attempt_id.as_uuid())
    .fetch_one(&mut *oauth_context)
    .await
    .unwrap();
    assert_eq!(successful_attempt.0, "succeeded");
    assert_eq!(successful_attempt.1, Some(first.user_id.as_uuid()));
    oauth_context.commit().await.unwrap();

    let rollback_attempt_id = OAuthAttemptId::generate();
    OAuthAttemptStore::create(
        &auth_persistence,
        OAuthAttemptCreate {
            id: rollback_attempt_id,
            state_hash: [0x75; 32],
            browser_binding_hash: [0x76; 32],
            pkce_verifier: ProtocolSecret::new(vec![b'E'; 43]),
        },
    )
    .await
    .unwrap();
    auth_persistence
        .claim([0x75; 32], [0x76; 32])
        .await
        .unwrap();
    let rolled_back_session_hash = [0x77; 32];
    assert!(
        auth_persistence
            .finalize_login(OAuthLoginFinalization {
                attempt_id: rollback_attempt_id,
                user_id: first.user_id,
                session_id: SessionId::generate(),
                session_verifier_hash: SessionVerifierHash::new(rolled_back_session_hash),
                session_csrf_token: CsrfToken::new([0x78; 32]),
                previous_session_verifier_hash: Some(SessionVerifierHash::new(final_session_hash)),
                completion_verifier_hash: final_completion_hash,
                request_id: CorrelationId::generate(),
            })
            .await
            .is_err()
    );
    assert!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(final_session_hash))
            .await
            .is_ok()
    );
    assert!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(rolled_back_session_hash))
            .await
            .is_err()
    );
    let mut oauth_context =
        begin_test_identity_context(auth_persistence.test_pool(), "oauth_protocol")
            .await
            .unwrap();
    let rollback_status: String =
        sqlx::query_scalar("SELECT status FROM linex.oauth_authorization_attempts WHERE id = $1")
            .bind(rollback_attempt_id.as_uuid())
            .fetch_one(&mut *oauth_context)
            .await
            .unwrap();
    assert_eq!(rollback_status, "processing");
    oauth_context.commit().await.unwrap();

    let session_hash = [0x66; 32];
    let session = auth_persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new(session_hash),
            csrf_token: CsrfToken::new([0x65; 32]),
        })
        .await
        .unwrap();
    let authenticated = auth_persistence
        .authenticate_and_renew(SessionVerifierHash::new(session_hash))
        .await
        .unwrap();
    assert_eq!(authenticated.id, session.id);
    assert_eq!(authenticated.user_id, session.user_id);
    assert!(!authenticated.renewed);
    let pinned: (i32, Vec<u8>) = sqlx::query_as(
        "SELECT inactivity_timeout_seconds, csrf_token \
         FROM linex.sessions WHERE id = $1",
    )
    .bind(session.id.as_uuid())
    .fetch_one(&mut migration)
    .await
    .unwrap();
    assert_eq!(pinned, (604_800, vec![0x65; 32]));

    // Renewal uses database time, writes only at min(24h, timeout/4), and
    // never moves the absolute deadline.
    sqlx::query(
        "UPDATE linex.sessions SET \
            created_at = transaction_timestamp() - interval '2 days', \
            last_seen_at = transaction_timestamp() - interval '23 hours 59 minutes', \
            inactivity_expires_at = LEAST(\
                transaction_timestamp() - interval '23 hours 59 minutes' + interval '7 days', \
                transaction_timestamp() + interval '28 days'\
            ), \
            absolute_expires_at = transaction_timestamp() + interval '28 days' \
            WHERE id = $1",
    )
    .bind(session.id.as_uuid())
    .execute(&mut migration)
    .await
    .unwrap();
    let before_threshold: time::OffsetDateTime =
        sqlx::query_scalar("SELECT last_seen_at FROM linex.sessions WHERE id = $1")
            .bind(session.id.as_uuid())
            .fetch_one(&mut migration)
            .await
            .unwrap();
    let not_renewed = auth_persistence
        .authenticate_and_renew(SessionVerifierHash::new(session_hash))
        .await
        .unwrap();
    assert!(!not_renewed.renewed);
    let unchanged: time::OffsetDateTime =
        sqlx::query_scalar("SELECT last_seen_at FROM linex.sessions WHERE id = $1")
            .bind(session.id.as_uuid())
            .fetch_one(&mut migration)
            .await
            .unwrap();
    assert_eq!(unchanged, before_threshold);

    sqlx::query(
        "UPDATE linex.sessions SET \
            last_seen_at = transaction_timestamp() - interval '24 hours', \
            inactivity_expires_at = LEAST(\
                transaction_timestamp() - interval '24 hours' + interval '7 days', \
                absolute_expires_at\
            ) WHERE id = $1",
    )
    .bind(session.id.as_uuid())
    .execute(&mut migration)
    .await
    .unwrap();
    let absolute_before_renewal: time::OffsetDateTime =
        sqlx::query_scalar("SELECT absolute_expires_at FROM linex.sessions WHERE id = $1")
            .bind(session.id.as_uuid())
            .fetch_one(&mut migration)
            .await
            .unwrap();
    let renewed = auth_persistence
        .authenticate_and_renew(SessionVerifierHash::new(session_hash))
        .await
        .unwrap();
    assert!(renewed.renewed);
    let absolute_after_renewal: time::OffsetDateTime =
        sqlx::query_scalar("SELECT absolute_expires_at FROM linex.sessions WHERE id = $1")
            .bind(session.id.as_uuid())
            .fetch_one(&mut migration)
            .await
            .unwrap();
    assert_eq!(absolute_after_renewal, absolute_before_renewal);

    // A rolling replica with a shorter configured policy must honor the
    // duration pinned into an existing row, while newly issued short sessions
    // use exactly one quarter of their policy below the 24-hour cap.
    let short_policy_replica = PostgresPersistence::connect_lazy_with_session_policy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(2).unwrap(),
        SessionPolicy::new(Duration::from_hours(4), Duration::from_hours(48)).unwrap(),
    )
    .unwrap();
    let default_pinned_hash = [0x95; 32];
    let default_pinned = auth_persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new(default_pinned_hash),
            csrf_token: CsrfToken::new([0x96; 32]),
        })
        .await
        .unwrap();
    sqlx::query(
        "UPDATE linex.sessions SET \
            created_at = transaction_timestamp() - interval '3 hours', \
            last_seen_at = transaction_timestamp() - interval '2 hours', \
            inactivity_expires_at = transaction_timestamp() + interval '6 days 22 hours', \
            absolute_expires_at = transaction_timestamp() + interval '29 days' \
         WHERE id = $1",
    )
    .bind(default_pinned.id.as_uuid())
    .execute(&mut migration)
    .await
    .unwrap();
    assert!(
        !short_policy_replica
            .authenticate_and_renew(SessionVerifierHash::new(default_pinned_hash))
            .await
            .unwrap()
            .renewed
    );

    let short_hash = [0x97; 32];
    let short = short_policy_replica
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new(short_hash),
            csrf_token: CsrfToken::new([0x98; 32]),
        })
        .await
        .unwrap();
    sqlx::query(
        "UPDATE linex.sessions SET \
            created_at = transaction_timestamp() - interval '2 hours', \
            last_seen_at = transaction_timestamp() - interval '59 minutes', \
            inactivity_expires_at = transaction_timestamp() + interval '3 hours 1 minute', \
            absolute_expires_at = transaction_timestamp() + interval '46 hours' \
         WHERE id = $1",
    )
    .bind(short.id.as_uuid())
    .execute(&mut migration)
    .await
    .unwrap();
    assert!(
        !short_policy_replica
            .authenticate_and_renew(SessionVerifierHash::new(short_hash))
            .await
            .unwrap()
            .renewed
    );
    sqlx::query(
        "UPDATE linex.sessions SET \
            last_seen_at = transaction_timestamp() - interval '1 hour', \
            inactivity_expires_at = transaction_timestamp() + interval '3 hours' \
         WHERE id = $1",
    )
    .bind(short.id.as_uuid())
    .execute(&mut migration)
    .await
    .unwrap();
    assert!(
        short_policy_replica
            .authenticate_and_renew(SessionVerifierHash::new(short_hash))
            .await
            .unwrap()
            .renewed
    );
    let short_pinned: i32 =
        sqlx::query_scalar("SELECT inactivity_timeout_seconds FROM linex.sessions WHERE id = $1")
            .bind(short.id.as_uuid())
            .fetch_one(&mut migration)
            .await
            .unwrap();
    assert_eq!(short_pinned, 14_400);
    short_policy_replica.close().await;

    for (boundary_hash, expiry_column) in [
        ([0x80; 32], "inactivity_expires_at"),
        ([0x81; 32], "absolute_expires_at"),
    ] {
        let boundary = auth_persistence
            .issue(SessionIssue {
                id: SessionId::generate(),
                user_id: first.user_id,
                verifier_hash: SessionVerifierHash::new(boundary_hash),
                csrf_token: CsrfToken::new([0x82; 32]),
            })
            .await
            .unwrap();
        let statement = if expiry_column == "inactivity_expires_at" {
            "UPDATE linex.sessions SET \
                created_at = transaction_timestamp() - interval '2 days', \
                last_seen_at = transaction_timestamp() - interval '1 day', \
                inactivity_expires_at = transaction_timestamp(), \
                absolute_expires_at = transaction_timestamp() + interval '28 days' \
             WHERE id = $1"
        } else {
            "UPDATE linex.sessions SET \
                created_at = transaction_timestamp() - interval '29 days', \
                last_seen_at = transaction_timestamp() - interval '1 day', \
                inactivity_expires_at = transaction_timestamp(), \
                absolute_expires_at = transaction_timestamp() \
             WHERE id = $1"
        };
        sqlx::query(statement)
            .bind(boundary.id.as_uuid())
            .execute(&mut migration)
            .await
            .unwrap();
        assert!(matches!(
            auth_persistence
                .authenticate_and_renew(SessionVerifierHash::new(boundary_hash))
                .await,
            Err(SessionFailure::Invalid)
        ));
    }

    // Multiple sessions remain independent until the explicit user-wide
    // primitive is invoked.
    let multi_a = [0x83; 32];
    let multi_b = [0x84; 32];
    for (hash, csrf) in [(multi_a, [0x85; 32]), (multi_b, [0x86; 32])] {
        auth_persistence
            .issue(SessionIssue {
                id: SessionId::generate(),
                user_id: first.user_id,
                verifier_hash: SessionVerifierHash::new(hash),
                csrf_token: CsrfToken::new(csrf),
            })
            .await
            .unwrap();
    }
    assert!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(multi_a))
            .await
            .is_ok()
    );
    assert!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(multi_b))
            .await
            .is_ok()
    );
    assert!(
        auth_persistence
            .revoke_all_for_user(first.user_id)
            .await
            .unwrap()
            >= 2
    );
    for hash in [multi_a, multi_b] {
        assert!(matches!(
            auth_persistence
                .authenticate_and_renew(SessionVerifierHash::new(hash))
                .await,
            Err(SessionFailure::Invalid)
        ));
    }

    // Rotation replaces the verifier and CSRF binding atomically while
    // preserving the original absolute deadline.
    let rotating_hash = [0x87; 32];
    let replacement_hash = [0x88; 32];
    let rotating = auth_persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new(rotating_hash),
            csrf_token: CsrfToken::new([0x89; 32]),
        })
        .await
        .unwrap();
    let replacement_id = SessionId::generate();
    let replacement = auth_persistence
        .rotate(SessionRotation {
            current_session_id: rotating.id,
            replacement_session_id: replacement_id,
            replacement_verifier_hash: SessionVerifierHash::new(replacement_hash),
            replacement_csrf_token: CsrfToken::new([0x8A; 32]),
        })
        .await
        .unwrap();
    assert_eq!(
        replacement.absolute_expires_at,
        rotating.absolute_expires_at
    );
    assert!(matches!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(rotating_hash))
            .await,
        Err(SessionFailure::Invalid)
    ));
    let replacement_authenticated = auth_persistence
        .authenticate_and_renew(SessionVerifierHash::new(replacement_hash))
        .await
        .unwrap();
    assert_eq!(replacement_authenticated.id, replacement_id);
    assert_eq!(replacement_authenticated.csrf_token.expose(), &[0x8A; 32]);
    auth_persistence
        .revoke_current(replacement_authenticated.id)
        .await
        .unwrap();
    assert_eq!(
        auth_persistence.revoke_current(replacement_id).await,
        Err(SessionFailure::Invalid)
    );

    // A second adapter instance sees issuance and invalidation immediately;
    // no replica-local cache or affinity participates.
    let second_replica = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(2).unwrap(),
    )
    .unwrap();
    let cross_replica_hash = [0x8B; 32];
    let cross_replica = auth_persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new(cross_replica_hash),
            csrf_token: CsrfToken::new([0x8C; 32]),
        })
        .await
        .unwrap();
    assert!(
        second_replica
            .authenticate_and_renew(SessionVerifierHash::new(cross_replica_hash))
            .await
            .is_ok()
    );
    second_replica
        .revoke_current(cross_replica.id)
        .await
        .unwrap();
    assert!(matches!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(cross_replica_hash))
            .await,
        Err(SessionFailure::Invalid)
    ));
    second_replica.close().await;

    // Renewal racing logout serializes on the row lock and is invalid after
    // the revocation commits regardless of which operation observed it first.
    let race_hash = [0x8D; 32];
    let race = auth_persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new(race_hash),
            csrf_token: CsrfToken::new([0x8E; 32]),
        })
        .await
        .unwrap();
    sqlx::query(
        "UPDATE linex.sessions SET \
            created_at = transaction_timestamp() - interval '2 days', \
            last_seen_at = transaction_timestamp() - interval '24 hours', \
            inactivity_expires_at = transaction_timestamp() + interval '6 days', \
            absolute_expires_at = transaction_timestamp() + interval '28 days' \
         WHERE id = $1",
    )
    .bind(race.id.as_uuid())
    .execute(&mut migration)
    .await
    .unwrap();
    let (_renewal_result, logout_result) = tokio::join!(
        auth_persistence.authenticate_and_renew(SessionVerifierHash::new(race_hash)),
        auth_persistence.revoke_current(race.id),
    );
    assert!(logout_result.is_ok());
    assert!(matches!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(race_hash))
            .await,
        Err(SessionFailure::Invalid)
    ));

    // Renewal racing a user-wide invalidation also serializes so the final
    // state is revoked, independent of which transaction wins first.
    let user_wide_race_hash = [0x8F; 32];
    let user_wide_race = auth_persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new(user_wide_race_hash),
            csrf_token: CsrfToken::new([0x90; 32]),
        })
        .await
        .unwrap();
    sqlx::query(
        "UPDATE linex.sessions SET \
            created_at = transaction_timestamp() - interval '2 days', \
            last_seen_at = transaction_timestamp() - interval '24 hours', \
            inactivity_expires_at = transaction_timestamp() + interval '6 days', \
            absolute_expires_at = transaction_timestamp() + interval '28 days' \
         WHERE id = $1",
    )
    .bind(user_wide_race.id.as_uuid())
    .execute(&mut migration)
    .await
    .unwrap();
    let (_renewal_result, invalidation_result) = tokio::join!(
        auth_persistence.authenticate_and_renew(SessionVerifierHash::new(user_wide_race_hash)),
        auth_persistence.revoke_all_for_user(first.user_id),
    );
    assert!(invalidation_result.unwrap() >= 1);
    assert!(matches!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(user_wide_race_hash))
            .await,
        Err(SessionFailure::Invalid)
    ));

    // Logout either prevents rotation or follows the committed replacement;
    // it can never leave the replacement credential active.
    let rotate_logout_hash = [0x91; 32];
    let rotate_logout = auth_persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new(rotate_logout_hash),
            csrf_token: CsrfToken::new([0x92; 32]),
        })
        .await
        .unwrap();
    let raced_replacement_hash = [0x93; 32];
    let raced_replacement_id = SessionId::generate();
    let (rotation_result, logout_result) = tokio::join!(
        auth_persistence.rotate(SessionRotation {
            current_session_id: rotate_logout.id,
            replacement_session_id: raced_replacement_id,
            replacement_verifier_hash: SessionVerifierHash::new(raced_replacement_hash),
            replacement_csrf_token: CsrfToken::new([0x94; 32]),
        }),
        auth_persistence.revoke_current(rotate_logout.id),
    );
    assert!(logout_result.is_ok());
    assert!(matches!(
        rotation_result,
        Ok(_) | Err(SessionFailure::Invalid)
    ));
    for hash in [rotate_logout_hash, raced_replacement_hash] {
        assert!(matches!(
            auth_persistence
                .authenticate_and_renew(SessionVerifierHash::new(hash))
                .await,
            Err(SessionFailure::Invalid)
        ));
    }

    // A revocation transaction can start first but pause at a barrier while a
    // later issuer wins the user lock. Revocation must sample its timestamp
    // after that lock and include the newly committed session without violating
    // revoked_at >= created_at.
    let late_issue_replica = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(2).unwrap(),
    )
    .unwrap();
    let late_issue_hash = [0xA1; 32];
    let late_issue_id = SessionId::generate();
    let issue_barrier = Arc::new(tokio::sync::Barrier::new(2));
    let (issue_committed, await_issue_commit) = tokio::sync::oneshot::channel();
    let issuing = {
        let barrier = Arc::clone(&issue_barrier);
        let persistence = &late_issue_replica;
        async move {
            barrier.wait().await;
            let result = persistence
                .issue(SessionIssue {
                    id: late_issue_id,
                    user_id: first.user_id,
                    verifier_hash: SessionVerifierHash::new(late_issue_hash),
                    csrf_token: CsrfToken::new([0xA2; 32]),
                })
                .await;
            let _ = issue_committed.send(());
            result
        }
    };
    let invalidating = {
        let barrier = Arc::clone(&issue_barrier);
        let persistence = &auth_persistence;
        async move {
            let mut transaction = persistence.test_pool().begin().await.unwrap();
            sqlx::query(
                "SELECT \
                    pg_catalog.set_config('linex.context_mode', 'identity_bootstrap', true), \
                    pg_catalog.set_config('linex.organization_id', '', true), \
                    pg_catalog.set_config('linex.user_id', '', true), \
                    pg_catalog.set_config('linex.system_actor', '', true), \
                    pg_catalog.set_config('linex.platform_admin_id', '', true), \
                    pg_catalog.set_config('linex.correlation_id', $1, true), \
                    pg_catalog.set_config('linex.bootstrap_operation', 'session_protocol', true), \
                    pg_catalog.set_config('linex.eligible_email', '', true)",
            )
            .bind(CorrelationId::generate().to_string())
            .execute(&mut *transaction)
            .await
            .unwrap();
            let transaction_started_at: time::OffsetDateTime =
                sqlx::query_scalar("SELECT transaction_timestamp()")
                    .fetch_one(&mut *transaction)
                    .await
                    .unwrap();
            sqlx::query("SELECT pg_sleep(0.01)")
                .execute(&mut *transaction)
                .await
                .unwrap();
            barrier.wait().await;
            await_issue_commit.await.unwrap();
            let count = revoke_all_for_user_in_transaction(
                &mut transaction,
                first.user_id,
                linex_application::SessionRevocationReason::UserWide,
            )
            .await
            .unwrap();
            transaction.commit().await.unwrap();
            (transaction_started_at, count)
        }
    };
    let (issued, (early_start, revoked_count)) = tokio::join!(issuing, invalidating);
    let issued = issued.unwrap();
    assert!(revoked_count >= 1);
    let (created_at, revoked_at): (time::OffsetDateTime, time::OffsetDateTime) =
        sqlx::query_as("SELECT created_at, revoked_at FROM linex.sessions WHERE id = $1")
            .bind(issued.id.as_uuid())
            .fetch_one(&mut migration)
            .await
            .unwrap();
    assert!(created_at > early_start);
    assert!(revoked_at >= created_at);
    assert!(matches!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(late_issue_hash))
            .await,
        Err(SessionFailure::Invalid)
    ));
    late_issue_replica.close().await;

    // The same forced lock order applies to a logout transaction that starts
    // before a later rotation. It follows the replacement and samples only
    // after locking that newer row.
    let late_rotation_replica = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(2).unwrap(),
    )
    .unwrap();
    let early_logout_hash = [0xA3; 32];
    let early_logout = auth_persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new(early_logout_hash),
            csrf_token: CsrfToken::new([0xA4; 32]),
        })
        .await
        .unwrap();
    let late_replacement_id = SessionId::generate();
    let late_replacement_hash = [0xA5; 32];
    let rotation_barrier = Arc::new(tokio::sync::Barrier::new(2));
    let (rotation_committed, await_rotation_commit) = tokio::sync::oneshot::channel();
    let rotating = {
        let barrier = Arc::clone(&rotation_barrier);
        let persistence = &late_rotation_replica;
        async move {
            barrier.wait().await;
            let result = persistence
                .rotate(SessionRotation {
                    current_session_id: early_logout.id,
                    replacement_session_id: late_replacement_id,
                    replacement_verifier_hash: SessionVerifierHash::new(late_replacement_hash),
                    replacement_csrf_token: CsrfToken::new([0xA6; 32]),
                })
                .await;
            let _ = rotation_committed.send(());
            result
        }
    };
    let logging_out = {
        let barrier = Arc::clone(&rotation_barrier);
        let persistence = &auth_persistence;
        async move {
            let mut transaction = persistence.test_pool().begin().await.unwrap();
            sqlx::query(
                "SELECT \
                    pg_catalog.set_config('linex.context_mode', 'identity_bootstrap', true), \
                    pg_catalog.set_config('linex.organization_id', '', true), \
                    pg_catalog.set_config('linex.user_id', '', true), \
                    pg_catalog.set_config('linex.system_actor', '', true), \
                    pg_catalog.set_config('linex.platform_admin_id', '', true), \
                    pg_catalog.set_config('linex.correlation_id', $1, true), \
                    pg_catalog.set_config('linex.bootstrap_operation', 'session_protocol', true), \
                    pg_catalog.set_config('linex.eligible_email', '', true)",
            )
            .bind(CorrelationId::generate().to_string())
            .execute(&mut *transaction)
            .await
            .unwrap();
            let transaction_started_at: time::OffsetDateTime =
                sqlx::query_scalar("SELECT transaction_timestamp()")
                    .fetch_one(&mut *transaction)
                    .await
                    .unwrap();
            sqlx::query("SELECT pg_sleep(0.01)")
                .execute(&mut *transaction)
                .await
                .unwrap();
            barrier.wait().await;
            await_rotation_commit.await.unwrap();
            revoke_current_in_transaction(&mut transaction, early_logout.id)
                .await
                .unwrap();
            transaction.commit().await.unwrap();
            transaction_started_at
        }
    };
    let (replacement, early_start) = tokio::join!(rotating, logging_out);
    let replacement = replacement.unwrap();
    let (created_at, revoked_at): (time::OffsetDateTime, time::OffsetDateTime) =
        sqlx::query_as("SELECT created_at, revoked_at FROM linex.sessions WHERE id = $1")
            .bind(replacement.id.as_uuid())
            .fetch_one(&mut migration)
            .await
            .unwrap();
    assert!(created_at > early_start);
    assert!(revoked_at >= created_at);
    assert!(matches!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(late_replacement_hash))
            .await,
        Err(SessionFailure::Invalid)
    ));
    late_rotation_replica.close().await;

    // Authentication with the old credential may finish before rotation and
    // body parsing may resume only after another issuance runs cleanup. The
    // ancestor must remain so current logout can still revoke the replacement.
    let retained_logout_hash = [0xA7; 32];
    let retained_logout = auth_persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new(retained_logout_hash),
            csrf_token: CsrfToken::new([0xA8; 32]),
        })
        .await
        .unwrap();
    let retained_replacement_hash = [0xA9; 32];
    let retained_replacement_id = SessionId::generate();
    auth_persistence
        .rotate(SessionRotation {
            current_session_id: retained_logout.id,
            replacement_session_id: retained_replacement_id,
            replacement_verifier_hash: SessionVerifierHash::new(retained_replacement_hash),
            replacement_csrf_token: CsrfToken::new([0xAA; 32]),
        })
        .await
        .unwrap();
    auth_persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new([0xAB; 32]),
            csrf_token: CsrfToken::new([0xAC; 32]),
        })
        .await
        .unwrap();
    let retained_ancestor_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM linex.sessions WHERE id = $1")
            .bind(retained_logout.id.as_uuid())
            .fetch_one(&mut migration)
            .await
            .unwrap();
    assert_eq!(retained_ancestor_count, 1);
    auth_persistence
        .revoke_current(retained_logout.id)
        .await
        .unwrap();
    assert!(matches!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(retained_replacement_hash))
            .await,
        Err(SessionFailure::Invalid)
    ));

    let unauthorized_delete = sqlx::query("DELETE FROM linex.sessions WHERE verifier_hash = $1")
        .bind(session_hash.as_slice())
        .execute(auth_persistence.test_pool())
        .await
        .unwrap();
    assert_eq!(unauthorized_delete.rows_affected(), 0);
    let guarded_session = auth_persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new([0xB5; 32]),
            csrf_token: CsrfToken::new([0xB6; 32]),
        })
        .await
        .unwrap();
    let mut valid_cleanup_context =
        begin_test_identity_context(auth_persistence.test_pool(), "session_protocol")
            .await
            .unwrap();
    let nonexpired_delete = sqlx::query("DELETE FROM linex.sessions WHERE id = $1")
        .bind(guarded_session.id.as_uuid())
        .execute(&mut *valid_cleanup_context)
        .await
        .unwrap();
    assert_eq!(nonexpired_delete.rows_affected(), 0);
    valid_cleanup_context.commit().await.unwrap();
    assert!(CleanupBatchSize::new(0).is_err());
    assert!(CleanupBatchSize::new(1_001).is_err());
    for invalid_limit in [0, 1_001] {
        let mut invalid_cleanup =
            begin_test_identity_context(auth_persistence.test_pool(), "session_protocol")
                .await
                .unwrap();
        assert_eq!(
            purge_expired_sessions_with_raw_limit_for_test(&mut invalid_cleanup, invalid_limit,)
                .await
                .unwrap(),
            0
        );
        invalid_cleanup.commit().await.unwrap();
    }
    let mut cleanup = begin_test_identity_context(auth_persistence.test_pool(), "session_protocol")
        .await
        .unwrap();
    purge_expired_sessions_in_transaction(&mut cleanup, CleanupBatchSize::STANDARD)
        .await
        .unwrap();
    cleanup.commit().await.unwrap();
    let purge_plan = sqlx::query_scalar::<_, String>(
        "EXPLAIN (FORMAT TEXT) SELECT id, revoked_at IS NOT NULL, revocation_reason, \
            inactivity_expires_at <= transaction_timestamp(), \
            absolute_expires_at <= transaction_timestamp() \
         FROM linex.sessions \
         WHERE revoked_at IS NOT NULL \
            OR inactivity_expires_at <= transaction_timestamp() \
            OR absolute_expires_at <= transaction_timestamp() \
         ORDER BY LEAST(inactivity_expires_at, absolute_expires_at), id \
         LIMIT 1000 FOR UPDATE SKIP LOCKED",
    )
    .fetch_all(&mut migration)
    .await
    .unwrap()
    .join("\n");
    assert!(purge_plan.contains("Limit"));
    assert!(purge_plan.contains("LockRows"));

    // The application decision and the defense-in-depth DELETE policy must
    // agree for every database-valid revocation/deadline combination.
    let observed_at: time::OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut migration)
        .await
        .unwrap();
    let rotation_replacement = SessionId::generate();
    sqlx::query(
        "INSERT INTO linex.sessions (id, user_id, verifier_hash, created_at, last_seen_at, \
            inactivity_expires_at, absolute_expires_at, inactivity_timeout_seconds, csrf_token) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, 604800, $8)",
    )
    .bind(rotation_replacement.as_uuid())
    .bind(first.user_id.as_uuid())
    .bind([0xC0_u8; 32].as_slice())
    .bind(observed_at - time::Duration::days(2))
    .bind(observed_at - time::Duration::days(1))
    .bind(observed_at + time::Duration::days(1))
    .bind(observed_at + time::Duration::days(20))
    .bind([0xC1_u8; 32].as_slice())
    .execute(&mut migration)
    .await
    .unwrap();
    let mut cleanup_cases = Vec::new();
    let mut fixture_byte = 0xC2_u8;
    for (revocation, reason) in [
        (SessionCleanupRevocation::Active, None),
        (SessionCleanupRevocation::Rotation, Some("rotation")),
        (SessionCleanupRevocation::Other, Some("user_wide")),
    ] {
        for (inactivity_reached, absolute_reached) in [(false, false), (true, false), (true, true)]
        {
            let (created_at, last_seen_at, inactivity_expires_at, absolute_expires_at) =
                match (inactivity_reached, absolute_reached) {
                    (false, false) => (
                        observed_at - time::Duration::days(2),
                        observed_at - time::Duration::days(1),
                        observed_at + time::Duration::days(1),
                        observed_at + time::Duration::days(20),
                    ),
                    (true, false) => (
                        observed_at - time::Duration::days(10),
                        observed_at - time::Duration::days(8),
                        observed_at - time::Duration::days(2),
                        observed_at + time::Duration::days(10),
                    ),
                    (true, true) => (
                        observed_at - time::Duration::days(20),
                        observed_at - time::Duration::days(15),
                        observed_at - time::Duration::days(10),
                        observed_at - time::Duration::days(1),
                    ),
                    _ => unreachable!("absolute expiry cannot precede inactivity expiry"),
                };
            let id = SessionId::generate();
            let verifier = [fixture_byte; 32];
            fixture_byte = fixture_byte.wrapping_add(1);
            let csrf = [fixture_byte; 32];
            fixture_byte = fixture_byte.wrapping_add(1);
            sqlx::query(
                "INSERT INTO linex.sessions (id, user_id, verifier_hash, created_at, last_seen_at, \
                    inactivity_expires_at, absolute_expires_at, revoked_at, \
                    inactivity_timeout_seconds, csrf_token, revocation_reason, replaced_by_session_id) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 604800, $9, $10, $11)",
            )
            .bind(id.as_uuid())
            .bind(first.user_id.as_uuid())
            .bind(verifier.as_slice())
            .bind(created_at)
            .bind(last_seen_at)
            .bind(inactivity_expires_at)
            .bind(absolute_expires_at)
            .bind(reason.map(|_| observed_at - time::Duration::minutes(30)))
            .bind(csrf.as_slice())
            .bind(reason)
            .bind((reason == Some("rotation")).then_some(rotation_replacement.as_uuid()))
            .execute(&mut migration)
            .await
            .unwrap();
            cleanup_cases.push((
                id,
                decide_session_cleanup(SessionCleanupFacts {
                    revocation,
                    inactivity_deadline_reached: inactivity_reached,
                    absolute_deadline_reached: absolute_reached,
                }),
            ));
        }
    }
    for (id, expected) in &cleanup_cases {
        let mut policy_probe =
            begin_test_identity_context(auth_persistence.test_pool(), "session_protocol")
                .await
                .unwrap();
        let affected = sqlx::query("DELETE FROM linex.sessions WHERE id = $1")
            .bind(id.as_uuid())
            .execute(&mut *policy_probe)
            .await
            .unwrap()
            .rows_affected();
        assert_eq!(
            affected,
            u64::from(*expected == SessionCleanupDecision::Delete),
            "RLS cleanup eligibility drifted for session {id}"
        );
        policy_probe.rollback().await.unwrap();
    }
    let mut policy_cleanup =
        begin_test_identity_context(auth_persistence.test_pool(), "session_protocol")
            .await
            .unwrap();
    purge_expired_sessions_in_transaction(&mut policy_cleanup, CleanupBatchSize::STANDARD)
        .await
        .unwrap();
    policy_cleanup.commit().await.unwrap();
    for (id, expected) in &cleanup_cases {
        let remains: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM linex.sessions WHERE id = $1)")
                .bind(id.as_uuid())
                .fetch_one(&mut migration)
                .await
                .unwrap();
        assert_eq!(remains, *expected == SessionCleanupDecision::Retain);
    }

    // A cleanup worker must skip a row locked by another connection instead
    // of blocking the batch, then remove it after the competing transaction
    // releases the lock.
    let locked_expired = SessionId::generate();
    let unlocked_expired = SessionId::generate();
    for (session_id, verifier, csrf) in [
        (locked_expired, [0xB1_u8; 32], [0xB2_u8; 32]),
        (unlocked_expired, [0xB3_u8; 32], [0xB4_u8; 32]),
    ] {
        sqlx::query(
            "INSERT INTO linex.sessions (id, user_id, verifier_hash, created_at, last_seen_at, \
                inactivity_expires_at, absolute_expires_at, revoked_at, \
                inactivity_timeout_seconds, csrf_token, revocation_reason) \
             VALUES ($1, $2, $3, transaction_timestamp() - interval '20 days', \
                transaction_timestamp() - interval '19 days', \
                transaction_timestamp() - interval '18 days', \
                transaction_timestamp() + interval '5 days', \
                transaction_timestamp() - interval '17 days', 604800, $4, 'user_wide')",
        )
        .bind(session_id.as_uuid())
        .bind(first.user_id.as_uuid())
        .bind(verifier.as_slice())
        .bind(csrf.as_slice())
        .execute(&mut migration)
        .await
        .unwrap();
    }
    let mut locked_row = migration.begin().await.unwrap();
    sqlx::query("SELECT id FROM linex.sessions WHERE id = $1 FOR UPDATE")
        .bind(locked_expired.as_uuid())
        .execute(&mut *locked_row)
        .await
        .unwrap();
    let mut cleanup = begin_test_identity_context(auth_persistence.test_pool(), "session_protocol")
        .await
        .unwrap();
    purge_expired_sessions_in_transaction(&mut cleanup, CleanupBatchSize::STANDARD)
        .await
        .unwrap();
    cleanup.commit().await.unwrap();
    let remaining_during_lock: Vec<uuid::Uuid> =
        sqlx::query_scalar("SELECT id FROM linex.sessions WHERE id = ANY($1) ORDER BY id")
            .bind([locked_expired.as_uuid(), unlocked_expired.as_uuid()])
            .fetch_all(&mut *locked_row)
            .await
            .unwrap();
    assert_eq!(remaining_during_lock, [locked_expired.as_uuid()]);
    locked_row.rollback().await.unwrap();
    let mut cleanup = begin_test_identity_context(auth_persistence.test_pool(), "session_protocol")
        .await
        .unwrap();
    purge_expired_sessions_in_transaction(&mut cleanup, CleanupBatchSize::STANDARD)
        .await
        .unwrap();
    cleanup.commit().await.unwrap();
    let expired_remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM linex.sessions WHERE id = ANY($1)")
            .bind([locked_expired.as_uuid(), unlocked_expired.as_uuid()])
            .fetch_one(&mut migration)
            .await
            .unwrap();
    assert_eq!(expired_remaining, 0);
    sqlx::query(
        "UPDATE linex.sessions SET \
            created_at = transaction_timestamp() - interval '8 days', \
            last_seen_at = transaction_timestamp() - interval '7 days', \
            inactivity_expires_at = transaction_timestamp() - interval '1 second', \
            absolute_expires_at = transaction_timestamp() + interval '1 day' \
         WHERE verifier_hash = $1",
    )
    .bind(session_hash.as_slice())
    .execute(&mut migration)
    .await
    .unwrap();
    assert!(
        auth_persistence
            .authenticate_and_renew(SessionVerifierHash::new(session_hash))
            .await
            .is_err()
    );
    auth_persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: first.user_id,
            verifier_hash: SessionVerifierHash::new([0x67; 32]),
            csrf_token: CsrfToken::new([0x68; 32]),
        })
        .await
        .unwrap();
    let expired_session_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM linex.sessions WHERE verifier_hash = $1")
            .bind(session_hash.as_slice())
            .fetch_one(auth_persistence.test_pool())
            .await
            .unwrap();
    assert_eq!(expired_session_count, 0);
    let forbidden_token_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'linex' \
           AND column_name IN ('access_token', 'refresh_token', 'oauth_token')",
    )
    .fetch_one(auth_persistence.test_pool())
    .await
    .unwrap();
    assert_eq!(forbidden_token_columns, 0);
    auth_persistence.close().await;

    // UUIDv7 and timestamptz constraints plus all tenant/platform RLS modes.
    let persistence = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(1).unwrap(),
    )
    .unwrap();
    let organization_a = OrganizationId::generate();
    let organization_b = OrganizationId::generate();
    let administrator = UserId::generate();
    let member_a = UserId::generate();
    let member_b = UserId::generate();
    let correlation = CorrelationId::generate();
    let mut migration = migration_connection(&migration_url).await;
    for user_id in [administrator, member_a, member_b] {
        sqlx::query(
            "INSERT INTO linex.users (id, created_at, lifecycle_state, revision, updated_at) \
             VALUES ($1, transaction_timestamp(), 'active', 1, transaction_timestamp())",
        )
        .bind(user_id.as_uuid())
        .execute(&mut migration)
        .await
        .unwrap();
    }
    drop(migration);
    let mut platform_global = begin_test_context(
        persistence.test_pool(),
        "platform_global",
        String::new(),
        String::new(),
        "",
        administrator.to_string(),
        correlation.to_string(),
    )
    .await
    .unwrap();
    for organization in [organization_a, organization_b] {
        sqlx::query(
            "INSERT INTO linex.organizations (\
                id, created_at, display_name, lifecycle_state, revision, updated_at, created_by_user_id, authorization_generation\
             ) VALUES ($1::uuid, $2::timestamptz, $3, 'active', 1, transaction_timestamp(), $4, 1)",
        )
        .bind(organization.to_string())
        .bind("2026-09-04T02:00:00+02:00")
        .bind(format!("Organization {organization}"))
        .bind(administrator.as_uuid())
        .execute(&mut *platform_global)
        .await
        .unwrap();
    }
    for (organization, user_id) in [(organization_a, member_a), (organization_b, member_b)] {
        sqlx::query(
            "INSERT INTO linex.organization_memberships (\
                id, organization_id, user_id, role, revision, created_at, updated_at\
             ) VALUES ($1, $2, $3, 'member', 1, transaction_timestamp(), transaction_timestamp())",
        )
        .bind(MembershipId::generate().as_uuid())
        .bind(organization.as_uuid())
        .bind(user_id.as_uuid())
        .execute(&mut *platform_global)
        .await
        .unwrap();
    }
    platform_global.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    let no_context_count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.organizations")
        .fetch_one(persistence.test_pool())
        .await
        .unwrap();
    assert_eq!(no_context_count, 0);
    assert!(
        sqlx::query("INSERT INTO linex.organizations (id, created_at, display_name, lifecycle_state, revision, updated_at, created_by_user_id, authorization_generation) VALUES ($1::uuid, now(), 'No context', 'active', 1, now(), $2, 1)")
            .bind(OrganizationId::generate().to_string())
            .bind(administrator.as_uuid())
            .execute(persistence.test_pool())
            .await
            .is_err()
    );

    for (selected, hidden, member_id) in [
        (organization_a, organization_b, member_a),
        (organization_b, organization_a, member_b),
    ] {
        let mut tenant = begin_test_context(
            persistence.test_pool(),
            "tenant",
            selected.to_string(),
            member_id.to_string(),
            "",
            String::new(),
            CorrelationId::generate().to_string(),
        )
        .await
        .unwrap();
        let selected_count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM linex.organizations WHERE id = $1::uuid")
                .bind(selected.to_string())
                .fetch_one(&mut *tenant)
                .await
                .unwrap();
        let hidden_count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM linex.organizations WHERE id = $1::uuid")
                .bind(hidden.to_string())
                .fetch_one(&mut *tenant)
                .await
                .unwrap();
        assert_eq!((selected_count, hidden_count), (1, 0));
        let own_update = sqlx::query(
            "UPDATE linex.organizations SET created_at = created_at WHERE id = $1::uuid",
        )
        .bind(selected.to_string())
        .execute(&mut *tenant)
        .await
        .unwrap();
        let cross_update = sqlx::query(
            "UPDATE linex.organizations SET created_at = created_at WHERE id = $1::uuid",
        )
        .bind(hidden.to_string())
        .execute(&mut *tenant)
        .await
        .unwrap();
        assert_eq!(
            (own_update.rows_affected(), cross_update.rows_affected()),
            (1, 0)
        );
        sqlx::query("SELECT pg_catalog.set_config('linex.context_mode', 'platform_global', true)")
            .execute(&mut *tenant)
            .await
            .unwrap();
        let escalated_count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.organizations")
            .fetch_one(&mut *tenant)
            .await
            .unwrap();
        assert_eq!(escalated_count, 0);
        tenant.commit().await.unwrap();
        assert_context_cleared(&persistence).await;
    }

    let mut platform_organization = begin_test_context(
        persistence.test_pool(),
        "platform_organization",
        organization_a.to_string(),
        String::new(),
        "",
        administrator.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let platform_count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.organizations")
        .fetch_one(&mut *platform_organization)
        .await
        .unwrap();
    assert_eq!(platform_count, 1);
    let foreign_exact_delete = sqlx::query(
        "DELETE FROM linex.organization_idempotency_records \
         WHERE organization_id = $1 AND actor_user_id = $2 \
           AND operation = 'membership.add' AND key_hash = $3 \
           AND expires_at <= transaction_timestamp()",
    )
    .bind(organization_b.as_uuid())
    .bind(administrator.as_uuid())
    .bind([0xC7_u8; 32].as_slice())
    .execute(&mut *platform_organization)
    .await
    .unwrap();
    assert_eq!(foreign_exact_delete.rows_affected(), 0);
    platform_organization.rollback().await.unwrap();
    assert_context_cleared(&persistence).await;

    let mut platform_wrong_actor = begin_test_context(
        persistence.test_pool(),
        "platform_global",
        String::new(),
        String::new(),
        "",
        administrator.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let wrong_actor_exact_delete = sqlx::query(
        "DELETE FROM linex.platform_idempotency_records \
         WHERE actor_user_id = $1 AND operation = 'organization.create' AND key_hash = $2 \
           AND expires_at <= transaction_timestamp()",
    )
    .bind(member_a.as_uuid())
    .bind([0xC8_u8; 32].as_slice())
    .execute(&mut *platform_wrong_actor)
    .await
    .unwrap();
    assert_eq!(wrong_actor_exact_delete.rows_affected(), 0);
    platform_wrong_actor.rollback().await.unwrap();
    assert_context_cleared(&persistence).await;

    let temporary_organization = OrganizationId::generate();
    let mut platform_global = begin_test_context(
        persistence.test_pool(),
        "platform_global",
        String::new(),
        String::new(),
        "",
        administrator.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO linex.organizations (id, created_at, display_name, lifecycle_state, revision, updated_at, created_by_user_id, authorization_generation) \
         VALUES ($1::uuid, $2::timestamptz, 'Temporary', 'active', 1, transaction_timestamp(), $3, 1)",
    )
    .bind(temporary_organization.to_string())
    .bind("2026-09-04T00:00:00Z")
    .bind(administrator.as_uuid())
    .execute(&mut *platform_global)
    .await
    .unwrap();
    let updated = sqlx::query(
        "UPDATE linex.organizations SET created_at = $2::timestamptz WHERE id = $1::uuid",
    )
    .bind(temporary_organization.to_string())
    .bind("2026-09-04T01:00:00Z")
    .execute(&mut *platform_global)
    .await
    .unwrap();
    let deleted = sqlx::query("DELETE FROM linex.organizations WHERE id = $1::uuid")
        .bind(temporary_organization.to_string())
        .execute(&mut *platform_global)
        .await
        .unwrap();
    assert_eq!((updated.rows_affected(), deleted.rows_affected()), (1, 1));
    let normalized_timestamp: bool = sqlx::query_scalar(
        "SELECT created_at = '2026-09-04T00:00:00Z'::timestamptz \
         FROM linex.organizations WHERE id = $1::uuid",
    )
    .bind(organization_a.to_string())
    .fetch_one(&mut *platform_global)
    .await
    .unwrap();
    assert!(normalized_timestamp);
    platform_global.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    let mut system_tenant = begin_test_context(
        persistence.test_pool(),
        "tenant",
        organization_a.to_string(),
        String::new(),
        "manager",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let system_count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.organizations")
        .fetch_one(&mut *system_tenant)
        .await
        .unwrap();
    assert_eq!(system_count, 1);
    system_tenant.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    let mut malformed = begin_test_context(
        persistence.test_pool(),
        "platform_global",
        organization_b.to_string(),
        String::new(),
        "",
        "not-a-uuid".to_owned(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let malformed_count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.organizations")
        .fetch_one(&mut *malformed)
        .await
        .unwrap();
    assert_eq!(malformed_count, 0);
    malformed.rollback().await.unwrap();

    let mut mixed_tenant = begin_test_context(
        persistence.test_pool(),
        "tenant",
        organization_a.to_string(),
        UserId::generate().to_string(),
        "manager",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let mixed_count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.organizations")
        .fetch_one(&mut *mixed_tenant)
        .await
        .unwrap();
    assert_eq!(mixed_count, 0);
    mixed_tenant.rollback().await.unwrap();
    assert_context_cleared(&persistence).await;

    for invalid_id in [
        "550e8400-e29b-11d4-a716-446655440000",
        "550e8400-e29b-41d4-a716-446655440000",
        "550e8400-e29b-81d4-a716-446655440000",
    ] {
        let mut invalid_version = begin_test_context(
            persistence.test_pool(),
            "platform_global",
            String::new(),
            String::new(),
            "",
            administrator.to_string(),
            CorrelationId::generate().to_string(),
        )
        .await
        .unwrap();
        assert!(
            sqlx::query(
                "INSERT INTO linex.organizations (id, created_at, display_name, lifecycle_state, revision, updated_at, created_by_user_id, authorization_generation) \
                 VALUES ($1::uuid, now(), 'Invalid', 'active', 1, now(), $2, 1)",
            )
            .bind(invalid_id)
            .bind(administrator.as_uuid())
            .execute(&mut *invalid_version)
            .await
            .is_err()
        );
        invalid_version.rollback().await.unwrap();
        assert_context_cleared(&persistence).await;
    }

    let timestamp_contract: bool = sqlx::query_scalar(
        "SELECT \
         (SELECT bool_and(attribute.atttypid = 'timestamptz'::regtype) \
          FROM pg_catalog.pg_attribute attribute \
          WHERE attribute.attrelid IN ('linex.users'::regclass, 'linex.organizations'::regclass) \
            AND attribute.attname = 'created_at') \
         AND current_setting('TimeZone') = 'UTC'",
    )
    .fetch_one(persistence.test_pool())
    .await
    .unwrap();
    assert!(timestamp_contract);

    let mut query_error = begin_test_context(
        persistence.test_pool(),
        "tenant",
        organization_a.to_string(),
        UserId::generate().to_string(),
        "",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    assert!(
        sqlx::query("SELECT 1 / 0")
            .execute(&mut *query_error)
            .await
            .is_err()
    );
    query_error.rollback().await.unwrap();
    assert_context_cleared(&persistence).await;

    let cancel_pool = persistence.test_pool().clone();
    let canceled = tokio::spawn(async move {
        let transaction = begin_test_context(
            &cancel_pool,
            "tenant",
            organization_a.to_string(),
            UserId::generate().to_string(),
            "",
            String::new(),
            CorrelationId::generate().to_string(),
        )
        .await
        .unwrap();
        std::future::pending::<()>().await;
        drop(transaction);
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    canceled.abort();
    let _ = canceled.await;
    assert_context_cleared(&persistence).await;
    persistence.close().await;

    // Corrupt, failed, gapped, mixed, and newer histories retain the generic
    // migration failure and public not-ready behavior. Reset advice is never
    // attached to these nonexact histories.
    for mutation in [
        "DELETE FROM linex._sqlx_migrations WHERE version = 6",
        "UPDATE linex._sqlx_migrations SET success = false WHERE version = 6",
        "UPDATE linex._sqlx_migrations SET checksum = decode(repeat('00', 48), 'hex') WHERE version = 1",
        "DELETE FROM linex._sqlx_migrations WHERE version = 1",
        "UPDATE linex._sqlx_migrations SET checksum = decode('77231ea9ae3160a549ca31b93b8696fa727522b1b0611ad23fc4e96cf42156e270c57e267a07a0d3285206f8e0193ca4', 'hex') WHERE version = 3",
        "INSERT INTO linex._sqlx_migrations(version, description, success, checksum, execution_time) SELECT max(version) + 1, 'synthetic newer', true, decode(repeat('00', 48), 'hex'), 0 FROM linex._sqlx_migrations",
    ] {
        reset_schema(&migration_url).await;
        migrate(&runtime_url, &migration_url).await;
        let mut connection = migration_connection(&migration_url).await;
        connection.execute(mutation).await.unwrap();
        let error = verify_history(&mut connection).await.unwrap_err();
        assert!(matches!(
            error.kind(),
            PersistenceErrorKind::MigrationFailed | PersistenceErrorKind::SchemaIncompatible
        ));
        drop(connection);
        let migration_error = PostgresMigrator::new(
            migration_options(&migration_url),
            runtime_options(&runtime_url),
        )
        .migrate()
        .await
        .unwrap_err();
        assert_eq!(
            migration_error.kind(),
            PersistenceErrorKind::MigrationFailed
        );
        let not_ready = PostgresPersistence::connect_lazy(
            runtime_options(&runtime_url),
            RuntimePoolConfig::new(1).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            not_ready.readiness().await,
            ReadinessState::NotReady(_)
        ));
        not_ready.close().await;
    }

    // Failed and interrupted migrations leave no partial table/history row.
    let mut connection = migration_connection(&migration_url).await;
    connection
        .execute("DROP SCHEMA IF EXISTS linex_failure CASCADE")
        .await
        .unwrap();
    let failed = custom_migrator(
        "linex_failure",
        "linex_failure._sqlx_migrations",
        "CREATE TABLE linex_failure.partial(value integer); SELECT 1 / 0;",
    );
    assert!(failed.run(&mut connection).await.is_err());
    let partial_exists: bool =
        sqlx::query_scalar("SELECT to_regclass('linex_failure.partial') IS NOT NULL")
            .fetch_one(&mut connection)
            .await
            .unwrap();
    assert!(!partial_exists);

    connection
        .execute("DROP SCHEMA IF EXISTS linex_interrupt CASCADE")
        .await
        .unwrap();
    drop(connection);
    let interrupt_url = migration_url.clone();
    let interrupted = tokio::spawn(async move {
        let mut connection = migration_connection(&interrupt_url).await;
        custom_migrator(
            "linex_interrupt",
            "linex_interrupt._sqlx_migrations",
            "SELECT pg_sleep(1); CREATE TABLE linex_interrupt.partial(value integer);",
        )
        .run_direct(None, &mut connection, false)
        .await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    interrupted.abort();
    let _ = interrupted.await;
    let mut connection = migration_connection(&migration_url).await;
    let recovered = custom_migrator(
        "linex_interrupt",
        "linex_interrupt._sqlx_migrations",
        "CREATE TABLE linex_interrupt.recovered(value integer);",
    );
    tokio::time::timeout(Duration::from_secs(3), recovered.run(&mut connection))
        .await
        .expect("interrupted migration lock must be released")
        .unwrap();

    // Two simultaneous production migrators converge through the real workflow.
    drop(connection);
    reset_schema(&migration_url).await;
    tokio::join!(
        migrate(&runtime_url, &migration_url),
        migrate(&runtime_url, &migration_url),
    );
    let mut connection = migration_connection(&migration_url).await;
    let applied_versions: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM linex._sqlx_migrations ORDER BY version")
            .fetch_all(&mut connection)
            .await
            .unwrap();
    assert_eq!(
        applied_versions,
        (1..=MAX_SCHEMA_VERSION).collect::<Vec<_>>()
    );

    // A deliberately slow SQLx migration proves advisory-lock serialization.
    connection
        .execute("DROP SCHEMA IF EXISTS linex_concurrent CASCADE")
        .await
        .unwrap();
    drop(connection);
    let first_url = migration_url.clone();
    let second_url = migration_url.clone();
    let first = tokio::spawn(async move {
        let mut connection = migration_connection(&first_url).await;
        custom_migrator(
            "linex_concurrent",
            "linex_concurrent._sqlx_migrations",
            "SELECT pg_sleep(0.5); CREATE TABLE linex_concurrent.created(value integer);",
        )
        .run_direct(None, &mut connection, false)
        .await
    });
    let second = tokio::spawn(async move {
        let mut connection = migration_connection(&second_url).await;
        custom_migrator(
            "linex_concurrent",
            "linex_concurrent._sqlx_migrations",
            "SELECT pg_sleep(0.5); CREATE TABLE linex_concurrent.created(value integer);",
        )
        .run_direct(None, &mut connection, false)
        .await
    });
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();
    let mut connection = migration_connection(&migration_url).await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex_concurrent._sqlx_migrations")
        .fetch_one(&mut connection)
        .await
        .unwrap();
    assert_eq!(count, 1);

    // Live TLS chain and hostname checks for both connection constructors.
    for (bad_runtime_name, bad_migration_name) in [
        (
            "LINEX_TEST_DATABASE_RUNTIME_BAD_CA_URL",
            "LINEX_TEST_DATABASE_MIGRATION_BAD_CA_URL",
        ),
        (
            "LINEX_TEST_DATABASE_RUNTIME_BAD_HOST_URL",
            "LINEX_TEST_DATABASE_MIGRATION_BAD_HOST_URL",
        ),
    ] {
        let bad_runtime = required_test_url(bad_runtime_name);
        let bad_migration = required_test_url(bad_migration_name);
        let unavailable = PostgresPersistence::connect_lazy(
            runtime_options(&bad_runtime),
            RuntimePoolConfig::new(1).unwrap(),
        )
        .unwrap();
        assert_eq!(unavailable.readiness().await, ReadinessState::Unavailable);
        unavailable.close().await;
        let error = PostgresMigrator::new(
            migration_options(&bad_migration),
            runtime_options(&bad_runtime),
        )
        .migrate()
        .await
        .unwrap_err();
        assert_eq!(error.kind(), PersistenceErrorKind::Unavailable);
    }

    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
#[allow(
    clippy::too_many_lines,
    reason = "one real-database scenario verifies the coupled M2.3 invariants"
)]
async fn postgres_m2_3_contract() {
    let runtime_url = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    let migration_url = required_test_url("LINEX_TEST_DATABASE_MIGRATION_URL");
    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;

    let persistence = Arc::new(
        PostgresPersistence::connect_lazy(
            runtime_options(&runtime_url),
            RuntimePoolConfig::new(8).unwrap(),
        )
        .unwrap(),
    );
    let admin_identity = persistence
        .resolve_and_refresh(provider_identity(
            9_001,
            "numeric-admin",
            Some(("admin@example.invalid", true)),
        ))
        .await
        .unwrap();
    let owner_identity = persistence
        .resolve_and_refresh(provider_identity(
            9_002,
            "first-owner",
            Some(("Owner@BÜCHER.example", true)),
        ))
        .await
        .unwrap();
    let target_identity = persistence
        .resolve_and_refresh(provider_identity(
            9_003,
            "second-owner",
            Some(("second@example.invalid", true)),
        ))
        .await
        .unwrap();
    let ambiguous_a = persistence
        .resolve_and_refresh(provider_identity(
            9_004,
            "ambiguous-a",
            Some(("shared@example.invalid", true)),
        ))
        .await
        .unwrap();
    let _ambiguous_b = persistence
        .resolve_and_refresh(provider_identity(
            9_005,
            "ambiguous-b",
            Some(("SHARED@example.invalid", true)),
        ))
        .await
        .unwrap();
    let unverified_identity = persistence
        .resolve_and_refresh(provider_identity(9_006, "unverified", None))
        .await
        .unwrap();
    let suspended_admission_identity = persistence
        .resolve_and_refresh(provider_identity(
            9_007,
            "suspended-admission",
            Some(("suspended@example.invalid", true)),
        ))
        .await
        .unwrap();
    let concurrent_identity = persistence
        .resolve_and_refresh(provider_identity(
            9_008,
            "concurrent-admission",
            Some(("concurrent@example.invalid", true)),
        ))
        .await
        .unwrap();
    let refresh_identity = persistence
        .resolve_and_refresh(provider_identity(
            9_009,
            "refresh-race",
            Some(("race@example.invalid", true)),
        ))
        .await
        .unwrap();
    let oauth_race_identity = persistence
        .resolve_and_refresh(provider_identity(
            9_010,
            "oauth-suspension-race",
            Some(("oauth-race@example.invalid", true)),
        ))
        .await
        .unwrap();
    let expired_key_member_a = persistence
        .resolve_and_refresh(provider_identity(
            9_011,
            "expired-key-member-a",
            Some(("expired-key-a@example.invalid", true)),
        ))
        .await
        .unwrap();
    let expired_key_member_b = persistence
        .resolve_and_refresh(provider_identity(
            9_012,
            "expired-key-member-b",
            Some(("expired-key-b@example.invalid", true)),
        ))
        .await
        .unwrap();

    let allowlist = BTreeSet::from([9_001_i64]);
    let admin_authenticated = AuthenticatedUserContext::from_authenticated_session(
        admin_identity.user_id,
        CorrelationId::generate(),
    );
    let global_admin = authorize_platform_administrator(
        admin_authenticated,
        &admin_identity,
        &allowlist,
        PlatformScope::Global,
    )
    .unwrap();
    let organization_id = OrganizationId::generate();
    let create = CreateOrganizationCommand {
        organization_id,
        display_name: OrganizationName::new("  Acme Café  ").unwrap(),
        first_membership_id: MembershipId::generate(),
        first_owner_email: NormalizedEmail::new("owner@bücher.example").unwrap(),
        idempotency: test_idempotency(0x11),
    };
    let created = persistence
        .create_organization(global_admin, create.clone())
        .await
        .unwrap();
    assert!(!created.replayed);
    assert_eq!(created.first_owner.user_id, owner_identity.user_id);
    assert_eq!(created.first_owner.role, OrganizationRole::Owner);
    let replay = persistence
        .create_organization(global_admin, create.clone())
        .await
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.organization.id, created.organization.id);
    assert_eq!(replay.first_owner.id, created.first_owner.id);
    let mut platform_delete_guard = begin_test_context(
        persistence.test_pool(),
        "platform_global",
        String::new(),
        String::new(),
        "",
        admin_identity.user_id.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let nonexpired_platform_delete = sqlx::query(
        "DELETE FROM linex.platform_idempotency_records \
         WHERE actor_user_id = $1 AND operation = 'organization.create' AND key_hash = $2",
    )
    .bind(admin_identity.user_id.as_uuid())
    .bind(create.idempotency.key_hash.as_slice())
    .execute(&mut *platform_delete_guard)
    .await
    .unwrap();
    assert_eq!(nonexpired_platform_delete.rows_affected(), 0);
    let nonexpired_platform_lock_update = sqlx::query(
        "UPDATE linex.platform_idempotency_records SET id = id \
         WHERE actor_user_id = $1 AND operation = 'organization.create' AND key_hash = $2",
    )
    .bind(admin_identity.user_id.as_uuid())
    .bind(create.idempotency.key_hash.as_slice())
    .execute(&mut *platform_delete_guard)
    .await
    .unwrap();
    assert_eq!(nonexpired_platform_lock_update.rows_affected(), 0);
    platform_delete_guard.commit().await.unwrap();
    let mut mismatch = create.clone();
    mismatch.idempotency.request_fingerprint = [0xFE; 32];
    assert_eq!(
        persistence
            .create_organization(global_admin, mismatch)
            .await,
        Err(TenancyFailure::IdempotencyKeyReused)
    );

    let owner_authenticated = AuthenticatedUserContext::from_authenticated_session(
        owner_identity.user_id,
        CorrelationId::generate(),
    );
    let owner_authorization = persistence
        .membership_authorization(owner_authenticated, organization_id)
        .await
        .unwrap();
    let owner_context = authorize_organization_owner(
        authorize_organization_member(owner_authenticated, organization_id, owner_authorization)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        persistence
            .remove_membership_as_owner(
                owner_context,
                created.first_owner.id,
                Revision::new(1).unwrap(),
            )
            .await,
        Err(TenancyFailure::FinalOwnerRequired)
    );

    let add = AddMembershipCommand {
        membership_id: MembershipId::generate(),
        email: NormalizedEmail::new("SECOND@example.invalid").unwrap(),
        role: OrganizationRole::Member,
        idempotency: test_idempotency(0x21),
    };
    let added = persistence
        .add_membership_as_owner(owner_context, add.clone())
        .await
        .unwrap();
    assert!(!added.replayed);
    let add_replay = persistence
        .add_membership_as_owner(owner_context, add.clone())
        .await
        .unwrap();
    assert!(add_replay.replayed);
    assert_eq!(add_replay.membership.id, added.membership.id);
    let mut organization_delete_guard = begin_test_context(
        persistence.test_pool(),
        "tenant",
        organization_id.to_string(),
        owner_identity.user_id.to_string(),
        "",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let nonexpired_organization_delete = sqlx::query(
        "DELETE FROM linex.organization_idempotency_records \
         WHERE organization_id = $1 AND actor_user_id = $2 \
           AND operation = 'membership.add' AND key_hash = $3",
    )
    .bind(organization_id.as_uuid())
    .bind(owner_identity.user_id.as_uuid())
    .bind(add.idempotency.key_hash.as_slice())
    .execute(&mut *organization_delete_guard)
    .await
    .unwrap();
    assert_eq!(nonexpired_organization_delete.rows_affected(), 0);
    let nonexpired_organization_lock_update = sqlx::query(
        "UPDATE linex.organization_idempotency_records SET id = id \
         WHERE organization_id = $1 AND actor_user_id = $2 \
           AND operation = 'membership.add' AND key_hash = $3",
    )
    .bind(organization_id.as_uuid())
    .bind(owner_identity.user_id.as_uuid())
    .bind(add.idempotency.key_hash.as_slice())
    .execute(&mut *organization_delete_guard)
    .await
    .unwrap();
    assert_eq!(nonexpired_organization_lock_update.rows_affected(), 0);
    organization_delete_guard.commit().await.unwrap();
    let duplicate = AddMembershipCommand {
        membership_id: MembershipId::generate(),
        idempotency: test_idempotency(0x22),
        ..add
    };
    assert_eq!(
        persistence
            .add_membership_as_owner(owner_context, duplicate)
            .await,
        Err(TenancyFailure::MembershipExists)
    );

    let organization_two = OrganizationId::generate();
    let created_two = persistence
        .create_organization(
            global_admin,
            CreateOrganizationCommand {
                organization_id: organization_two,
                display_name: OrganizationName::new("Other organization").unwrap(),
                first_membership_id: MembershipId::generate(),
                first_owner_email: NormalizedEmail::new("owner@xn--bcher-kva.example").unwrap(),
                idempotency: test_idempotency(0x31),
            },
        )
        .await
        .unwrap();
    assert_eq!(created_two.first_owner.user_id, owner_identity.user_id);

    let scoped_admin_two = authorize_platform_administrator(
        admin_authenticated,
        &admin_identity,
        &allowlist,
        PlatformScope::Organization(organization_two),
    )
    .unwrap();
    let reason = AdministrativeReason::new("M2.3 integration verification").unwrap();
    let expiring_membership_command = AddMembershipCommand {
        membership_id: MembershipId::generate(),
        email: NormalizedEmail::new("expired-key-a@example.invalid").unwrap(),
        role: OrganizationRole::Member,
        idempotency: test_idempotency(0x3B),
    };
    let expiring_membership = persistence
        .add_membership_as_admin(
            scoped_admin_two,
            &reason,
            expiring_membership_command.clone(),
        )
        .await
        .unwrap();
    assert_eq!(
        expiring_membership.membership.user_id,
        expired_key_member_a.user_id
    );
    assert!(
        persistence
            .add_membership_as_admin(
                scoped_admin_two,
                &reason,
                expiring_membership_command.clone(),
            )
            .await
            .unwrap()
            .replayed
    );
    let changed_reason = AdministrativeReason::new("different support reason").unwrap();
    let mut changed_reason_command = expiring_membership_command.clone();
    changed_reason_command.membership_id = MembershipId::generate();
    changed_reason_command.idempotency.request_fingerprint = [0xBC; 32];
    assert_eq!(
        persistence
            .add_membership_as_admin(scoped_admin_two, &changed_reason, changed_reason_command,)
            .await,
        Err(TenancyFailure::IdempotencyKeyReused)
    );

    insert_expired_organization_idempotency_backlog(
        &persistence,
        organization_two,
        admin_identity.user_id,
    )
    .await;
    let mut organization_lock_only_update = begin_test_context(
        persistence.test_pool(),
        "platform_organization",
        organization_two.to_string(),
        String::new(),
        "",
        admin_identity.user_id.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let expired_organization_record: uuid::Uuid = sqlx::query_scalar(
        "SELECT id FROM linex.organization_idempotency_records \
         WHERE expires_at <= transaction_timestamp() ORDER BY expires_at, id LIMIT 1",
    )
    .fetch_one(&mut *organization_lock_only_update)
    .await
    .unwrap();
    assert!(
        sqlx::query("UPDATE linex.organization_idempotency_records SET id = $2 WHERE id = $1")
            .bind(expired_organization_record)
            .bind(IdempotencyRecordId::generate().as_uuid())
            .execute(&mut *organization_lock_only_update)
            .await
            .is_err(),
        "lock-only UPDATE(id) privilege must not mutate an expired organization record"
    );
    organization_lock_only_update.rollback().await.unwrap();
    let mut membership_expiry = migration_connection(&migration_url).await;
    install_platform_test_context(
        &mut membership_expiry,
        "platform_organization",
        organization_two.to_string(),
        admin_identity.user_id,
    )
    .await;
    sqlx::query(
        "UPDATE linex.organization_idempotency_records \
         SET created_at = transaction_timestamp() - interval '25 hours', \
             expires_at = transaction_timestamp() - interval '1 hour' \
         WHERE organization_id = $1 AND actor_user_id = $2 \
           AND operation = 'membership.add' AND key_hash = $3",
    )
    .bind(organization_two.as_uuid())
    .bind(admin_identity.user_id.as_uuid())
    .bind(expiring_membership_command.idempotency.key_hash.as_slice())
    .execute(&mut membership_expiry)
    .await
    .unwrap();
    let reused_membership_key = persistence
        .add_membership_as_admin(
            scoped_admin_two,
            &reason,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("expired-key-b@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: expiring_membership_command.idempotency,
            },
        )
        .await
        .unwrap();
    assert!(!reused_membership_key.replayed);
    assert_eq!(
        reused_membership_key.membership.user_id,
        expired_key_member_b.user_id
    );
    let older_membership_backlog: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM linex.organization_idempotency_records \
         WHERE organization_id = $1 AND expires_at <= transaction_timestamp()",
    )
    .bind(organization_two.as_uuid())
    .fetch_one(&mut membership_expiry)
    .await
    .unwrap();
    assert_eq!(older_membership_backlog, 1);
    drop(membership_expiry);

    let unlocked_organization_cleanup = IdempotencyRecordId::generate();
    let mut organization_cleanup_fixture = migration_connection(&migration_url).await;
    install_platform_test_context(
        &mut organization_cleanup_fixture,
        "platform_organization",
        organization_two.to_string(),
        admin_identity.user_id,
    )
    .await;
    sqlx::query(
        "INSERT INTO linex.organization_idempotency_records (id, organization_id, \
            actor_user_id, operation, key_hash, request_fingerprint, response_status, \
            response_body, created_at, expires_at) \
         VALUES ($1, $2, $3, 'membership.add', $4, $5, 201, '{}'::jsonb, \
            transaction_timestamp() - interval '25 hours', \
            transaction_timestamp() - interval '1 hour')",
    )
    .bind(unlocked_organization_cleanup.as_uuid())
    .bind(organization_two.as_uuid())
    .bind(admin_identity.user_id.as_uuid())
    .bind([0xD3_u8; 32].as_slice())
    .bind([0xD4_u8; 32].as_slice())
    .execute(&mut organization_cleanup_fixture)
    .await
    .unwrap();
    let mut organization_lock_connection = migration_connection(&migration_url).await;
    install_platform_test_context(
        &mut organization_lock_connection,
        "platform_organization",
        organization_two.to_string(),
        admin_identity.user_id,
    )
    .await;
    let mut locked_organization_cleanup = organization_lock_connection.begin().await.unwrap();
    let locked_organization_cleanup_id: uuid::Uuid = sqlx::query_scalar(
        "SELECT id FROM linex.organization_idempotency_records \
         WHERE organization_id = $1 AND actor_user_id = $2 \
           AND expires_at <= transaction_timestamp() \
         ORDER BY expires_at, id LIMIT 1 FOR UPDATE",
    )
    .bind(organization_two.as_uuid())
    .bind(admin_identity.user_id.as_uuid())
    .fetch_one(&mut *locked_organization_cleanup)
    .await
    .unwrap();
    assert_ne!(
        locked_organization_cleanup_id,
        unlocked_organization_cleanup.as_uuid()
    );
    let organization_cleanup_replica = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(2).unwrap(),
    )
    .unwrap();
    let deleted = tokio::time::timeout(Duration::from_millis(250), async {
        let mut cleanup = begin_test_context(
            organization_cleanup_replica.test_pool(),
            "platform_organization",
            organization_two.to_string(),
            String::new(),
            "",
            admin_identity.user_id.to_string(),
            CorrelationId::generate().to_string(),
        )
        .await
        .unwrap();
        let deleted =
            purge_expired_organization_idempotency(&mut cleanup, CleanupBatchSize::STANDARD)
                .await
                .unwrap();
        cleanup.commit().await.unwrap();
        deleted
    })
    .await
    .expect("organization cleanup must skip a competing row lock");
    assert_eq!(deleted, 1);
    let organization_rows_during_lock: Vec<uuid::Uuid> = sqlx::query_scalar(
        "SELECT id FROM linex.organization_idempotency_records \
         WHERE id = ANY($1) ORDER BY id",
    )
    .bind([
        locked_organization_cleanup_id,
        unlocked_organization_cleanup.as_uuid(),
    ])
    .fetch_all(&mut *locked_organization_cleanup)
    .await
    .unwrap();
    assert_eq!(
        organization_rows_during_lock,
        [locked_organization_cleanup_id]
    );
    locked_organization_cleanup.rollback().await.unwrap();
    let mut cleanup = begin_test_context(
        organization_cleanup_replica.test_pool(),
        "platform_organization",
        organization_two.to_string(),
        String::new(),
        "",
        admin_identity.user_id.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    assert_eq!(
        purge_expired_organization_idempotency(&mut cleanup, CleanupBatchSize::STANDARD)
            .await
            .unwrap(),
        1
    );
    cleanup.commit().await.unwrap();
    organization_cleanup_replica.close().await;

    let organization_three = OrganizationId::generate();
    let created_three = persistence
        .create_organization(
            global_admin,
            CreateOrganizationCommand {
                organization_id: organization_three,
                display_name: OrganizationName::new("Final Owner proof").unwrap(),
                first_membership_id: MembershipId::generate(),
                first_owner_email: NormalizedEmail::new("owner@xn--bcher-kva.example").unwrap(),
                idempotency: test_idempotency(0x39),
            },
        )
        .await
        .unwrap();
    let scoped_admin_three = authorize_platform_administrator(
        admin_authenticated,
        &admin_identity,
        &allowlist,
        PlatformScope::Organization(organization_three),
    )
    .unwrap();
    assert_eq!(
        persistence
            .remove_membership_as_admin(
                scoped_admin_three,
                &reason,
                created_three.first_owner.id,
                created_three.first_owner.revision,
            )
            .await,
        Err(TenancyFailure::FinalOwnerRequired)
    );
    let mut ambiguous_lock_connection = migration_connection(&migration_url).await;
    let mut locked_ambiguous_user = ambiguous_lock_connection.begin().await.unwrap();
    let first_ambiguous_user: uuid::Uuid = sqlx::query_scalar(
        "SELECT user_id FROM linex.github_verified_emails \
         WHERE normalized_email = 'shared@example.invalid' ORDER BY user_id LIMIT 1",
    )
    .fetch_one(&mut *locked_ambiguous_user)
    .await
    .unwrap();
    sqlx::query("SELECT id FROM linex.users WHERE id = $1 FOR UPDATE")
        .bind(first_ambiguous_user)
        .execute(&mut *locked_ambiguous_user)
        .await
        .unwrap();
    let ambiguous_admission = tokio::time::timeout(
        Duration::from_millis(250),
        persistence.add_membership_as_admin(
            scoped_admin_two,
            &reason,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("shared@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(0x32),
            },
        ),
    )
    .await
    .expect("ambiguous admission must reject before waiting for a candidate user lock");
    assert_eq!(
        ambiguous_admission,
        Err(TenancyFailure::EligibleAccountNotFound)
    );
    locked_ambiguous_user.rollback().await.unwrap();
    for (email, key) in [
        ("missing@example.invalid", 0x33),
        ("unverified@example.invalid", 0x34),
    ] {
        assert_eq!(
            persistence
                .add_membership_as_admin(
                    scoped_admin_two,
                    &reason,
                    AddMembershipCommand {
                        membership_id: MembershipId::generate(),
                        email: NormalizedEmail::new(email).unwrap(),
                        role: OrganizationRole::Member,
                        idempotency: test_idempotency(key),
                    },
                )
                .await,
            Err(TenancyFailure::EligibleAccountNotFound)
        );
    }
    let suspended_admission = persistence
        .transition_user(
            global_admin,
            &reason,
            suspended_admission_identity.user_id,
            Revision::new(1).unwrap(),
            UserState::Suspended,
            &[9_001],
        )
        .await
        .unwrap();
    assert_eq!(suspended_admission.state, UserState::Suspended);
    assert_eq!(
        persistence
            .add_membership_as_admin(
                scoped_admin_two,
                &reason,
                AddMembershipCommand {
                    membership_id: MembershipId::generate(),
                    email: NormalizedEmail::new("suspended@example.invalid").unwrap(),
                    role: OrganizationRole::Member,
                    idempotency: test_idempotency(0x35),
                },
            )
            .await,
        Err(TenancyFailure::EligibleAccountNotFound)
    );

    let concurrent_add_one = {
        let persistence = persistence.clone();
        let reason = reason.clone();
        tokio::spawn(async move {
            persistence
                .add_membership_as_admin(
                    scoped_admin_two,
                    &reason,
                    AddMembershipCommand {
                        membership_id: MembershipId::generate(),
                        email: NormalizedEmail::new("concurrent@example.invalid").unwrap(),
                        role: OrganizationRole::Member,
                        idempotency: test_idempotency(0x36),
                    },
                )
                .await
        })
    };
    let concurrent_add_two = {
        let persistence = persistence.clone();
        let reason = reason.clone();
        tokio::spawn(async move {
            persistence
                .add_membership_as_admin(
                    scoped_admin_two,
                    &reason,
                    AddMembershipCommand {
                        membership_id: MembershipId::generate(),
                        email: NormalizedEmail::new("CONCURRENT@example.invalid").unwrap(),
                        role: OrganizationRole::Member,
                        idempotency: test_idempotency(0x37),
                    },
                )
                .await
        })
    };
    let (concurrent_add_one, concurrent_add_two) =
        tokio::join!(concurrent_add_one, concurrent_add_two);
    let concurrent_outcomes = [concurrent_add_one.unwrap(), concurrent_add_two.unwrap()];
    assert_eq!(
        concurrent_outcomes
            .iter()
            .filter(|outcome| outcome.is_ok())
            .count(),
        1
    );
    assert_eq!(
        concurrent_outcomes
            .iter()
            .filter(|outcome| matches!(outcome, Err(TenancyFailure::MembershipExists)))
            .count(),
        1
    );

    let admission_race = {
        let persistence = persistence.clone();
        let reason = reason.clone();
        tokio::spawn(async move {
            persistence
                .add_membership_as_admin(
                    scoped_admin_two,
                    &reason,
                    AddMembershipCommand {
                        membership_id: MembershipId::generate(),
                        email: NormalizedEmail::new("race@example.invalid").unwrap(),
                        role: OrganizationRole::Member,
                        idempotency: test_idempotency(0x38),
                    },
                )
                .await
        })
    };
    let refresh_race = {
        let persistence = persistence.clone();
        tokio::spawn(async move {
            persistence
                .resolve_and_refresh(provider_identity(
                    9_009,
                    "refresh-race-renamed",
                    Some(("after-race@example.invalid", true)),
                ))
                .await
        })
    };
    let (admission_race, refresh_race) = tokio::join!(admission_race, refresh_race);
    let admission_race = admission_race.unwrap();
    refresh_race.unwrap().unwrap();
    assert!(matches!(
        &admission_race,
        Ok(_) | Err(TenancyFailure::EligibleAccountNotFound)
    ));
    let admin_members = persistence
        .list_admin_members(scoped_admin_two, &reason, None, 100)
        .await
        .unwrap();
    assert_eq!(
        admin_members
            .items
            .iter()
            .any(|member| member.user_id == refresh_identity.user_id),
        admission_race.is_ok()
    );
    assert!(
        admin_members
            .items
            .iter()
            .any(|member| member.user_id == concurrent_identity.user_id)
    );
    assert_eq!(
        unverified_identity.verified_email_status,
        VerifiedEmailStatus::Missing
    );

    persistence
        .resolve_and_refresh(provider_identity(
            9_003,
            "renamed-second-owner",
            Some(("changed@example.invalid", true)),
        ))
        .await
        .unwrap();
    let members = persistence
        .list_members(owner_context.member(), None, 25)
        .await
        .unwrap();
    assert!(
        members
            .items
            .iter()
            .any(|membership| membership.user_id == target_identity.user_id)
    );

    let promoted = persistence
        .change_membership_as_owner(
            owner_context,
            added.membership.id,
            Revision::new(1).unwrap(),
            OrganizationRole::Owner,
        )
        .await
        .unwrap();
    let target_authenticated = AuthenticatedUserContext::from_authenticated_session(
        target_identity.user_id,
        CorrelationId::generate(),
    );
    let target_authorization = persistence
        .membership_authorization(target_authenticated, organization_id)
        .await
        .unwrap();
    let target_owner = authorize_organization_owner(
        authorize_organization_member(target_authenticated, organization_id, target_authorization)
            .unwrap(),
    )
    .unwrap();
    let first = {
        let persistence = persistence.clone();
        tokio::spawn(async move {
            persistence
                .change_membership_as_owner(
                    owner_context,
                    created.first_owner.id,
                    Revision::new(1).unwrap(),
                    OrganizationRole::Member,
                )
                .await
        })
    };
    let second = {
        let persistence = persistence.clone();
        tokio::spawn(async move {
            persistence
                .change_membership_as_owner(
                    target_owner,
                    promoted.id,
                    promoted.revision,
                    OrganizationRole::Member,
                )
                .await
        })
    };
    let (first, second) = tokio::join!(first, second);
    let outcomes = [first.unwrap(), second.unwrap()];
    assert_eq!(outcomes.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        outcomes
            .iter()
            .filter(|result| matches!(result, Err(TenancyFailure::FinalOwnerRequired)))
            .count(),
        1
    );

    let scoped_admin = authorize_platform_administrator(
        admin_authenticated,
        &admin_identity,
        &allowlist,
        PlatformScope::Organization(organization_id),
    )
    .unwrap();
    let suspended = persistence
        .transition_organization(
            scoped_admin,
            &AdministrativeReason::new("Security review hold").unwrap(),
            Revision::new(1).unwrap(),
            OrganizationState::Suspended,
        )
        .await
        .unwrap();
    assert_eq!(suspended.state, OrganizationState::Suspended);
    let suspended_authorization = persistence
        .membership_authorization(owner_authenticated, organization_id)
        .await
        .unwrap();
    assert_eq!(
        authorize_organization_member(
            owner_authenticated,
            organization_id,
            suspended_authorization,
        ),
        Err(TenancyFailure::OrganizationSuspended)
    );
    let active_authorization = persistence
        .membership_authorization(owner_authenticated, organization_two)
        .await
        .unwrap();
    let active_member =
        authorize_organization_member(owner_authenticated, organization_two, active_authorization)
            .unwrap();
    assert_eq!(
        persistence
            .get_organization(active_member)
            .await
            .unwrap()
            .state,
        OrganizationState::Active
    );
    let self_organizations = persistence
        .list_current_organizations(owner_authenticated, None, 25)
        .await
        .unwrap();
    assert_eq!(self_organizations.items.len(), 3);

    let oauth_race_attempt_id = OAuthAttemptId::generate();
    OAuthAttemptStore::create(
        persistence.as_ref(),
        OAuthAttemptCreate {
            id: oauth_race_attempt_id,
            state_hash: [0xE1; 32],
            browser_binding_hash: [0xE2; 32],
            pkce_verifier: ProtocolSecret::new(vec![b'R'; 43]),
        },
    )
    .await
    .unwrap();
    persistence.claim([0xE1; 32], [0xE2; 32]).await.unwrap();
    let oauth_session_verifier = [0xE3; 32];
    let oauth_completion_verifier = [0xE4; 32];
    let oauth_finalize_race = {
        let persistence = persistence.clone();
        tokio::spawn(async move {
            persistence
                .finalize_login(OAuthLoginFinalization {
                    attempt_id: oauth_race_attempt_id,
                    user_id: oauth_race_identity.user_id,
                    session_id: SessionId::generate(),
                    session_verifier_hash: SessionVerifierHash::new(oauth_session_verifier),
                    session_csrf_token: CsrfToken::new([0xE5; 32]),
                    previous_session_verifier_hash: None,
                    completion_verifier_hash: oauth_completion_verifier,
                    request_id: CorrelationId::generate(),
                })
                .await
        })
    };
    let oauth_suspension_race = {
        let persistence = persistence.clone();
        let reason = reason.clone();
        tokio::spawn(async move {
            persistence
                .transition_user(
                    global_admin,
                    &reason,
                    oauth_race_identity.user_id,
                    Revision::new(1).unwrap(),
                    UserState::Suspended,
                    &[9_001],
                )
                .await
        })
    };
    let (oauth_finalize_race, oauth_suspension_race) =
        tokio::join!(oauth_finalize_race, oauth_suspension_race);
    let oauth_finalize_race = oauth_finalize_race.unwrap();
    assert_eq!(
        oauth_suspension_race.unwrap().unwrap().state,
        UserState::Suspended
    );
    let completion = persistence
        .consume(oauth_completion_verifier)
        .await
        .unwrap();
    match oauth_finalize_race {
        Ok(session) => {
            assert_eq!(session.user_id, oauth_race_identity.user_id);
            assert_eq!(completion.outcome, OAuthCompletionOutcome::Authenticated);
        }
        Err(AuthFailure::AccountSuspended) => {
            assert_eq!(completion.outcome, OAuthCompletionOutcome::AccountSuspended);
        }
        other => panic!("unexpected OAuth/suspension race outcome: {other:?}"),
    }
    assert!(matches!(
        persistence
            .authenticate_and_renew(SessionVerifierHash::new(oauth_session_verifier))
            .await,
        Err(SessionFailure::Invalid)
    ));

    insert_expired_platform_idempotency_backlog(&persistence, admin_identity.user_id).await;
    let mut platform_lock_only_update = begin_test_context(
        persistence.test_pool(),
        "platform_global",
        String::new(),
        String::new(),
        "",
        admin_identity.user_id.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let expired_platform_record: uuid::Uuid = sqlx::query_scalar(
        "SELECT id FROM linex.platform_idempotency_records \
         WHERE expires_at <= transaction_timestamp() ORDER BY expires_at, id LIMIT 1",
    )
    .fetch_one(&mut *platform_lock_only_update)
    .await
    .unwrap();
    assert!(
        sqlx::query("UPDATE linex.platform_idempotency_records SET id = $2 WHERE id = $1")
            .bind(expired_platform_record)
            .bind(IdempotencyRecordId::generate().as_uuid())
            .execute(&mut *platform_lock_only_update)
            .await
            .is_err(),
        "lock-only UPDATE(id) privilege must not mutate an expired platform record"
    );
    platform_lock_only_update.rollback().await.unwrap();
    let mut expiry_check = migration_connection(&migration_url).await;
    install_platform_test_context(
        &mut expiry_check,
        "platform_global",
        String::new(),
        admin_identity.user_id,
    )
    .await;
    sqlx::query(
        "UPDATE linex.platform_idempotency_records \
         SET created_at = transaction_timestamp() - interval '25 hours', \
             expires_at = transaction_timestamp() - interval '1 hour' \
         WHERE response_location = $1",
    )
    .bind(format!("/api/v1/admin/organizations/{organization_id}"))
    .execute(&mut expiry_check)
    .await
    .unwrap();
    let reused_platform_key = persistence
        .create_organization(
            global_admin,
            CreateOrganizationCommand {
                organization_id: OrganizationId::generate(),
                display_name: OrganizationName::new("Exact idempotency replacement proof").unwrap(),
                first_membership_id: MembershipId::generate(),
                first_owner_email: NormalizedEmail::new("owner@xn--bcher-kva.example").unwrap(),
                idempotency: test_idempotency(0x11),
            },
        )
        .await
        .unwrap();
    assert!(!reused_platform_key.replayed);
    let expired_record_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM linex.platform_idempotency_records \
         WHERE response_location = $1)",
    )
    .bind(format!("/api/v1/admin/organizations/{organization_id}"))
    .fetch_one(&mut expiry_check)
    .await
    .unwrap();
    assert!(!expired_record_exists);
    let older_platform_backlog: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM linex.platform_idempotency_records \
         WHERE expires_at <= transaction_timestamp()",
    )
    .fetch_one(&mut expiry_check)
    .await
    .unwrap();
    assert_eq!(older_platform_backlog, 1);
    drop(expiry_check);

    let unlocked_platform_cleanup = IdempotencyRecordId::generate();
    let mut platform_cleanup_fixture = migration_connection(&migration_url).await;
    install_platform_test_context(
        &mut platform_cleanup_fixture,
        "platform_global",
        String::new(),
        admin_identity.user_id,
    )
    .await;
    sqlx::query(
        "INSERT INTO linex.platform_idempotency_records (id, actor_user_id, operation, \
            key_hash, request_fingerprint, response_status, response_body, created_at, expires_at) \
         VALUES ($1, $2, 'organization.create', $3, $4, 201, '{}'::jsonb, \
            transaction_timestamp() - interval '25 hours', \
            transaction_timestamp() - interval '1 hour')",
    )
    .bind(unlocked_platform_cleanup.as_uuid())
    .bind(admin_identity.user_id.as_uuid())
    .bind([0xD5_u8; 32].as_slice())
    .bind([0xD6_u8; 32].as_slice())
    .execute(&mut platform_cleanup_fixture)
    .await
    .unwrap();
    let mut platform_lock_connection = migration_connection(&migration_url).await;
    install_platform_test_context(
        &mut platform_lock_connection,
        "platform_global",
        String::new(),
        admin_identity.user_id,
    )
    .await;
    let mut locked_platform_cleanup = platform_lock_connection.begin().await.unwrap();
    let locked_platform_cleanup_id: uuid::Uuid = sqlx::query_scalar(
        "SELECT id FROM linex.platform_idempotency_records \
         WHERE actor_user_id = $1 AND expires_at <= transaction_timestamp() \
         ORDER BY expires_at, id LIMIT 1 FOR UPDATE",
    )
    .bind(admin_identity.user_id.as_uuid())
    .fetch_one(&mut *locked_platform_cleanup)
    .await
    .unwrap();
    assert_ne!(
        locked_platform_cleanup_id,
        unlocked_platform_cleanup.as_uuid()
    );
    let platform_cleanup_replica = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(2).unwrap(),
    )
    .unwrap();
    let deleted = tokio::time::timeout(Duration::from_millis(250), async {
        let mut cleanup = begin_test_context(
            platform_cleanup_replica.test_pool(),
            "platform_global",
            String::new(),
            String::new(),
            "",
            admin_identity.user_id.to_string(),
            CorrelationId::generate().to_string(),
        )
        .await
        .unwrap();
        let deleted = purge_expired_platform_idempotency(&mut cleanup, CleanupBatchSize::STANDARD)
            .await
            .unwrap();
        cleanup.commit().await.unwrap();
        deleted
    })
    .await
    .expect("platform cleanup must skip a competing row lock");
    assert_eq!(deleted, 1);
    let platform_rows_during_lock: Vec<uuid::Uuid> = sqlx::query_scalar(
        "SELECT id FROM linex.platform_idempotency_records WHERE id = ANY($1) ORDER BY id",
    )
    .bind([
        locked_platform_cleanup_id,
        unlocked_platform_cleanup.as_uuid(),
    ])
    .fetch_all(&mut *locked_platform_cleanup)
    .await
    .unwrap();
    assert_eq!(platform_rows_during_lock, [locked_platform_cleanup_id]);
    locked_platform_cleanup.rollback().await.unwrap();
    let mut cleanup = begin_test_context(
        platform_cleanup_replica.test_pool(),
        "platform_global",
        String::new(),
        String::new(),
        "",
        admin_identity.user_id.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    assert_eq!(
        purge_expired_platform_idempotency(&mut cleanup, CleanupBatchSize::STANDARD)
            .await
            .unwrap(),
        1
    );
    cleanup.commit().await.unwrap();
    platform_cleanup_replica.close().await;

    let verifier = [0xD1; 32];
    let rotating_session = persistence
        .issue(SessionIssue {
            id: SessionId::generate(),
            user_id: target_identity.user_id,
            verifier_hash: SessionVerifierHash::new(verifier),
            csrf_token: CsrfToken::new([0xD2; 32]),
        })
        .await
        .unwrap();
    let replacement_verifier = [0xD3; 32];
    let rotation_race = {
        let persistence = persistence.clone();
        tokio::spawn(async move {
            persistence
                .rotate(SessionRotation {
                    current_session_id: rotating_session.id,
                    replacement_session_id: SessionId::generate(),
                    replacement_verifier_hash: SessionVerifierHash::new(replacement_verifier),
                    replacement_csrf_token: CsrfToken::new([0xD4; 32]),
                })
                .await
        })
    };
    let suspension_race = {
        let persistence = persistence.clone();
        tokio::spawn(async move {
            persistence
                .transition_user(
                    global_admin,
                    &AdministrativeReason::new("Confirmed account compromise").unwrap(),
                    target_identity.user_id,
                    Revision::new(1).unwrap(),
                    UserState::Suspended,
                    &[9_001],
                )
                .await
        })
    };
    let (rotation_race, suspension_race) = tokio::join!(rotation_race, suspension_race);
    assert!(matches!(
        rotation_race.unwrap(),
        Ok(_) | Err(SessionFailure::Invalid)
    ));
    let suspended_user = suspension_race.unwrap().unwrap();
    assert_eq!(suspended_user.state, UserState::Suspended);
    let replica = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(2).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        replica
            .authenticate_and_renew(SessionVerifierHash::new(verifier))
            .await,
        Err(SessionFailure::Invalid)
    ));
    assert!(matches!(
        replica
            .authenticate_and_renew(SessionVerifierHash::new(replacement_verifier))
            .await,
        Err(SessionFailure::Invalid)
    ));
    persistence
        .transition_user(
            global_admin,
            &AdministrativeReason::new("Investigation completed").unwrap(),
            target_identity.user_id,
            suspended_user.revision,
            UserState::Active,
            &[9_001],
        )
        .await
        .unwrap();
    assert!(matches!(
        replica
            .authenticate_and_renew(SessionVerifierHash::new(verifier))
            .await,
        Err(SessionFailure::Invalid)
    ));
    assert_eq!(
        persistence
            .transition_user(
                global_admin,
                &reason,
                admin_identity.user_id,
                Revision::new(1).unwrap(),
                UserState::Suspended,
                &[9_001],
            )
            .await,
        Err(TenancyFailure::AdministratorLockoutPrevented)
    );
    replica.close().await;

    let mut migration = migration_connection(&migration_url).await;
    sqlx::query("REVOKE INSERT ON linex.audit_events FROM linex_runtime")
        .execute(&mut migration)
        .await
        .unwrap();
    let failed = persistence
        .transition_organization(
            scoped_admin_two,
            &AdministrativeReason::new("Audit failure rollback proof").unwrap(),
            Revision::new(1).unwrap(),
            OrganizationState::Suspended,
        )
        .await;
    assert_eq!(failed, Err(TenancyFailure::Unavailable));
    let mut platform_check = begin_test_context(
        persistence.test_pool(),
        "platform_organization",
        organization_two.to_string(),
        String::new(),
        "",
        admin_identity.user_id.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let unchanged: (String, i64) =
        sqlx::query_as("SELECT lifecycle_state, revision FROM linex.organizations WHERE id = $1")
            .bind(organization_two.as_uuid())
            .fetch_one(&mut *platform_check)
            .await
            .unwrap();
    platform_check.rollback().await.unwrap();
    assert_eq!(unchanged, ("active".to_owned(), 1));
    sqlx::query("GRANT INSERT ON linex.audit_events TO linex_runtime")
        .execute(&mut migration)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE linex.audit_events DISABLE ROW LEVEL SECURITY")
        .execute(&mut migration)
        .await
        .unwrap();
    let audit: (i64, bool) = sqlx::query_as(
        "SELECT count(*), bool_and( \
            position('@' in COALESCE(before_state::text, '')) = 0 \
            AND position('@' in COALESCE(after_state::text, '')) = 0) \
         FROM linex.audit_events",
    )
    .fetch_one(&mut migration)
    .await
    .unwrap();
    sqlx::query("ALTER TABLE linex.audit_events ENABLE ROW LEVEL SECURITY")
        .execute(&mut migration)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE linex.audit_events FORCE ROW LEVEL SECURITY")
        .execute(&mut migration)
        .await
        .unwrap();
    assert!(audit.0 >= 9);
    assert!(audit.1);
    let mut platform_check = begin_test_context(
        persistence.test_pool(),
        "platform_global",
        String::new(),
        String::new(),
        "",
        admin_identity.user_id.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let structural: (i64, i64) = sqlx::query_as(
        "SELECT \
            (SELECT count(*) FROM linex.organizations WHERE id = $1), \
            (SELECT count(*) FROM linex.organization_memberships WHERE organization_id = $1)",
    )
    .bind(organization_id.as_uuid())
    .fetch_one(&mut *platform_check)
    .await
    .unwrap();
    assert_eq!(structural.0, 1);
    assert_eq!(structural.1, 2);
    platform_check.rollback().await.unwrap();
    drop(migration);

    let no_context_memberships: i64 =
        sqlx::query_scalar("SELECT count(*) FROM linex.organization_memberships")
            .fetch_one(persistence.test_pool())
            .await
            .unwrap();
    assert_eq!(no_context_memberships, 0);
    assert_eq!(ambiguous_a.github_user_id.get(), 9_004);

    persistence.close().await;
    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
#[allow(
    clippy::too_many_lines,
    reason = "one real-database scenario verifies the coupled M2.4 authorization invariants"
)]
async fn postgres_m2_4_contract() {
    let runtime_url = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    let migration_url = required_test_url("LINEX_TEST_DATABASE_MIGRATION_URL");

    // A populated schema-6 installation upgrades in place and receives the
    // conservative initial authorization generation.
    reset_schema(&migration_url).await;
    let upgrade_user = UserId::generate();
    let upgrade_organization = OrganizationId::generate();
    let mut upgrade = migration_connection(&migration_url).await;
    embedded_migrator()
        .run_direct(Some(6), &mut upgrade, false)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE linex.organizations DISABLE ROW LEVEL SECURITY")
        .execute(&mut upgrade)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO linex.users (id, created_at, lifecycle_state, revision, updated_at) \
         VALUES ($1, transaction_timestamp(), 'active', 1, transaction_timestamp())",
    )
    .bind(upgrade_user.as_uuid())
    .execute(&mut upgrade)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO linex.organizations (id, created_at, display_name, lifecycle_state, \
            revision, updated_at, created_by_user_id) \
         VALUES ($1, transaction_timestamp(), 'Upgrade fixture', 'active', 1, \
            transaction_timestamp(), $2)",
    )
    .bind(upgrade_organization.as_uuid())
    .bind(upgrade_user.as_uuid())
    .execute(&mut upgrade)
    .await
    .unwrap();
    sqlx::query("ALTER TABLE linex.organizations ENABLE ROW LEVEL SECURITY")
        .execute(&mut upgrade)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE linex.organizations FORCE ROW LEVEL SECURITY")
        .execute(&mut upgrade)
        .await
        .unwrap();
    drop(upgrade);
    migrate(&runtime_url, &migration_url).await;
    let mut upgraded = migration_connection(&migration_url).await;
    sqlx::query("ALTER TABLE linex.organizations DISABLE ROW LEVEL SECURITY")
        .execute(&mut upgraded)
        .await
        .unwrap();
    let upgraded_generation: i64 = sqlx::query_scalar(
        "SELECT authorization_generation FROM linex.organizations WHERE id = $1",
    )
    .bind(upgrade_organization.as_uuid())
    .fetch_one(&mut upgraded)
    .await
    .unwrap();
    assert_eq!(upgraded_generation, 1);
    sqlx::query("ALTER TABLE linex.organizations ENABLE ROW LEVEL SECURITY")
        .execute(&mut upgraded)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE linex.organizations FORCE ROW LEVEL SECURITY")
        .execute(&mut upgraded)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM linex._sqlx_migrations WHERE version = 7 AND success",
        )
        .fetch_one(&mut upgraded)
        .await
        .unwrap(),
        1
    );
    drop(upgraded);

    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
    let persistence = Arc::new(
        PostgresPersistence::connect_lazy(
            runtime_options(&runtime_url),
            RuntimePoolConfig::new(8).unwrap(),
        )
        .unwrap(),
    );
    let replica = Arc::new(
        PostgresPersistence::connect_lazy(
            runtime_options(&runtime_url),
            RuntimePoolConfig::new(4).unwrap(),
        )
        .unwrap(),
    );

    let admin_identity = persistence
        .resolve_and_refresh(provider_identity(
            10_001,
            "roles-admin",
            Some(("roles-admin@example.invalid", true)),
        ))
        .await
        .unwrap();
    let owner_identity = persistence
        .resolve_and_refresh(provider_identity(
            10_002,
            "roles-owner",
            Some(("roles-owner@example.invalid", true)),
        ))
        .await
        .unwrap();
    let member_identity = persistence
        .resolve_and_refresh(provider_identity(
            10_003,
            "roles-member",
            Some(("roles-member@example.invalid", true)),
        ))
        .await
        .unwrap();
    let concurrent_identity = persistence
        .resolve_and_refresh(provider_identity(
            10_004,
            "roles-concurrent",
            Some(("roles-concurrent@example.invalid", true)),
        ))
        .await
        .unwrap();
    let outsider_identity = persistence
        .resolve_and_refresh(provider_identity(
            10_005,
            "roles-outsider",
            Some(("roles-outsider@example.invalid", true)),
        ))
        .await
        .unwrap();

    let allowlist = BTreeSet::from([10_001_i64]);
    let admin_authenticated = AuthenticatedUserContext::from_authenticated_session(
        admin_identity.user_id,
        CorrelationId::generate(),
    );
    let global_admin = authorize_platform_administrator(
        admin_authenticated,
        &admin_identity,
        &allowlist,
        PlatformScope::Global,
    )
    .unwrap();
    let organization_id = OrganizationId::generate();
    let organization = persistence
        .create_organization(
            global_admin,
            CreateOrganizationCommand {
                organization_id,
                display_name: OrganizationName::new("Project role organization").unwrap(),
                first_membership_id: MembershipId::generate(),
                first_owner_email: NormalizedEmail::new("roles-owner@example.invalid").unwrap(),
                idempotency: test_idempotency(0x41),
            },
        )
        .await
        .unwrap();
    let other_organization_id = OrganizationId::generate();
    let other_organization = persistence
        .create_organization(
            global_admin,
            CreateOrganizationCommand {
                organization_id: other_organization_id,
                display_name: OrganizationName::new("Other role organization").unwrap(),
                first_membership_id: MembershipId::generate(),
                first_owner_email: NormalizedEmail::new("roles-concurrent@example.invalid")
                    .unwrap(),
                idempotency: test_idempotency(0x42),
            },
        )
        .await
        .unwrap();

    let owner_authenticated = AuthenticatedUserContext::from_authenticated_session(
        owner_identity.user_id,
        CorrelationId::generate(),
    );
    let owner_membership = persistence
        .membership_authorization(owner_authenticated, organization_id)
        .await
        .unwrap();
    let owner = authorize_organization_owner(
        authorize_organization_member(owner_authenticated, organization_id, owner_membership)
            .unwrap(),
    )
    .unwrap();
    let member = persistence
        .add_membership_as_owner(
            owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("roles-member@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(0x43),
            },
        )
        .await
        .unwrap()
        .membership;
    let concurrent_member = persistence
        .add_membership_as_owner(
            owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("roles-concurrent@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(0x44),
            },
        )
        .await
        .unwrap()
        .membership;

    // Migration-owner fixtures create only the final-compatible project roots;
    // no product project-creation path exists in M2.4.
    let project_id = ProjectId::generate();
    let second_project_id = ProjectId::generate();
    let other_project_id = ProjectId::generate();
    let mut fixtures = migration_connection(&migration_url).await;
    sqlx::query("ALTER TABLE linex.projects DISABLE ROW LEVEL SECURITY")
        .execute(&mut fixtures)
        .await
        .unwrap();
    for (project, organization_id, creator) in [
        (project_id, organization_id, owner_identity.user_id),
        (second_project_id, organization_id, owner_identity.user_id),
        (
            other_project_id,
            other_organization_id,
            concurrent_identity.user_id,
        ),
    ] {
        sqlx::query(
            "INSERT INTO linex.projects (id, organization_id, created_by_user_id, created_at, display_name, lifecycle_state, revision, updated_at, grant_generation) \
             VALUES ($1, $2, $3, transaction_timestamp(), 'Project fixture', 'draft', 1, transaction_timestamp(), 1)",
        )
        .bind(project.as_uuid())
        .bind(organization_id.as_uuid())
        .bind(creator.as_uuid())
        .execute(&mut fixtures)
        .await
        .unwrap();
    }
    sqlx::query("ALTER TABLE linex.projects ENABLE ROW LEVEL SECURITY")
        .execute(&mut fixtures)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE linex.projects FORCE ROW LEVEL SECURITY")
        .execute(&mut fixtures)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE linex.project_role_assignments DISABLE ROW LEVEL SECURITY")
        .execute(&mut fixtures)
        .await
        .unwrap();

    // Composite parentage, Owner exclusion, and one-role-per-project are hard
    // database invariants in addition to application checks.
    assert!(
        sqlx::query(
            "INSERT INTO linex.project_role_assignments (id, organization_id, project_id, \
                organization_membership_id, membership_role, role, revision, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, 'member', 'viewer', 1, transaction_timestamp(), transaction_timestamp())",
        )
        .bind(ProjectRoleAssignmentId::generate().as_uuid())
        .bind(organization_id.as_uuid())
        .bind(other_project_id.as_uuid())
        .bind(member.id.as_uuid())
        .execute(&mut fixtures)
        .await
        .is_err()
    );
    assert!(
        sqlx::query(
            "INSERT INTO linex.project_role_assignments (id, organization_id, project_id, \
                organization_membership_id, membership_role, role, revision, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, 'member', 'viewer', 1, transaction_timestamp(), transaction_timestamp())",
        )
        .bind(ProjectRoleAssignmentId::generate().as_uuid())
        .bind(organization_id.as_uuid())
        .bind(project_id.as_uuid())
        .bind(organization.first_owner.id.as_uuid())
        .execute(&mut fixtures)
        .await
        .is_err()
    );
    sqlx::query("ALTER TABLE linex.project_role_assignments ENABLE ROW LEVEL SECURITY")
        .execute(&mut fixtures)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE linex.project_role_assignments FORCE ROW LEVEL SECURITY")
        .execute(&mut fixtures)
        .await
        .unwrap();
    drop(fixtures);

    let owner_list = authorize_project::<ListProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        project_id,
    )
    .await
    .unwrap();
    let member_authenticated = AuthenticatedUserContext::from_authenticated_session(
        member_identity.user_id,
        CorrelationId::generate(),
    );
    assert_eq!(
        authorize_project::<RequestMerge>(persistence.as_ref(), member_authenticated, project_id)
            .await,
        Err(TenancyFailure::NotFound)
    );
    let outsider_authenticated = AuthenticatedUserContext::from_authenticated_session(
        outsider_identity.user_id,
        CorrelationId::generate(),
    );
    assert_eq!(
        authorize_project::<RequestMerge>(
            persistence.as_ref(),
            outsider_authenticated,
            project_id,
        )
        .await,
        Err(TenancyFailure::NotFound)
    );

    // Every protected ordinary role transaction locks its active actor before
    // acquiring organization locks. Suspension therefore cannot commit while
    // list/add/change/remove is paused after that user lock.
    let race_member = persistence
        .add_membership_as_owner(
            owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("roles-outsider@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(0x50),
            },
        )
        .await
        .unwrap()
        .membership;
    let race_reason = AdministrativeReason::new("Actor lock race verification").unwrap();
    let list_operation = {
        let persistence = Arc::clone(&persistence);
        async move {
            persistence
                .list_project_roles(owner_list, None, None, 100)
                .await
        }
    };
    let (_, mut owner_user_revision) = assert_user_suspension_serializes_after_role_operation(
        Arc::clone(&persistence),
        global_admin,
        race_reason.clone(),
        owner_identity.user_id,
        Revision::new(1).unwrap(),
        list_operation,
    )
    .await;

    let owner_manage = authorize_project::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        project_id,
    )
    .await
    .unwrap();
    let race_assignment_id = ProjectRoleAssignmentId::generate();
    let add_operation = {
        let persistence = Arc::clone(&persistence);
        async move {
            persistence
                .add_project_role(
                    owner_manage,
                    None,
                    AddProjectRoleCommand {
                        assignment_id: race_assignment_id,
                        membership_id: race_member.id,
                        role: ProjectRole::Viewer,
                        idempotency: test_idempotency(0x51),
                    },
                )
                .await
        }
    };
    let (race_assignment, revision) = assert_user_suspension_serializes_after_role_operation(
        Arc::clone(&persistence),
        global_admin,
        race_reason.clone(),
        owner_identity.user_id,
        owner_user_revision,
        add_operation,
    )
    .await;
    owner_user_revision = revision;
    let race_assignment = race_assignment.assignment;

    let owner_manage = authorize_project::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        project_id,
    )
    .await
    .unwrap();
    let change_operation = {
        let persistence = Arc::clone(&persistence);
        async move {
            persistence
                .change_project_role(
                    owner_manage,
                    None,
                    race_assignment.id,
                    race_assignment.revision,
                    ProjectRole::Developer,
                )
                .await
        }
    };
    let (race_assignment, revision) = assert_user_suspension_serializes_after_role_operation(
        Arc::clone(&persistence),
        global_admin,
        race_reason.clone(),
        owner_identity.user_id,
        owner_user_revision,
        change_operation,
    )
    .await;
    owner_user_revision = revision;

    let owner_manage = authorize_project::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        project_id,
    )
    .await
    .unwrap();
    let remove_operation = {
        let persistence = Arc::clone(&persistence);
        async move {
            persistence
                .remove_project_role(
                    owner_manage,
                    None,
                    race_assignment.id,
                    race_assignment.revision,
                )
                .await
        }
    };
    let _ = assert_user_suspension_serializes_after_role_operation(
        Arc::clone(&persistence),
        global_admin,
        race_reason,
        owner_identity.user_id,
        owner_user_revision,
        remove_operation,
    )
    .await;

    let owner_manage = authorize_project::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        project_id,
    )
    .await
    .unwrap();

    let add = AddProjectRoleCommand {
        assignment_id: ProjectRoleAssignmentId::generate(),
        membership_id: member.id,
        role: ProjectRole::Developer,
        idempotency: test_idempotency(0x45),
    };
    let assignment = persistence
        .add_project_role(owner_manage, None, add)
        .await
        .unwrap();
    assert!(!assignment.replayed);
    let replay = persistence
        .add_project_role(owner_manage, None, add)
        .await
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.assignment.id, assignment.assignment.id);
    let mut reused = add;
    reused.idempotency.request_fingerprint = [0xFF; 32];
    assert_eq!(
        persistence
            .add_project_role(owner_manage, None, reused)
            .await,
        Err(TenancyFailure::IdempotencyKeyReused)
    );
    assert_eq!(
        persistence
            .add_project_role(
                owner_manage,
                None,
                AddProjectRoleCommand {
                    assignment_id: ProjectRoleAssignmentId::generate(),
                    membership_id: organization.first_owner.id,
                    role: ProjectRole::Viewer,
                    idempotency: test_idempotency(0x46),
                },
            )
            .await,
        Err(TenancyFailure::ProjectRoleNotAssignable)
    );
    assert_eq!(
        persistence
            .add_project_role(
                owner_manage,
                None,
                AddProjectRoleCommand {
                    assignment_id: ProjectRoleAssignmentId::generate(),
                    membership_id: other_organization.first_owner.id,
                    role: ProjectRole::Viewer,
                    idempotency: test_idempotency(0x47),
                },
            )
            .await,
        Err(TenancyFailure::NotFound)
    );

    assert_eq!(
        authorize_project::<RequestMerge>(
            replica.as_ref(),
            member_authenticated,
            second_project_id
        )
        .await,
        Err(TenancyFailure::NotFound)
    );
    let second_project_manage = authorize_project::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        second_project_id,
    )
    .await
    .unwrap();
    assert_eq!(
        persistence
            .remove_project_role(
                second_project_manage,
                None,
                assignment.assignment.id,
                assignment.assignment.revision,
            )
            .await,
        Err(TenancyFailure::NotFound)
    );

    let merge_grant =
        authorize_project::<RequestMerge>(replica.as_ref(), member_authenticated, project_id)
            .await
            .unwrap();
    let accepted = AcceptedAuthorization::from_grant(merge_grant);
    let generation_before = merge_grant.authority_revision().organization_generation;
    let downgraded = persistence
        .change_project_role(
            owner_manage,
            None,
            assignment.assignment.id,
            assignment.assignment.revision,
            ProjectRole::Viewer,
        )
        .await
        .unwrap();
    assert_eq!(downgraded.role, ProjectRole::Viewer);
    assert_eq!(
        persistence
            .change_project_role(
                owner_manage,
                None,
                assignment.assignment.id,
                assignment.assignment.revision,
                ProjectRole::Operator,
            )
            .await,
        Err(TenancyFailure::RevisionConflict)
    );
    assert_eq!(
        recheck_project(replica.as_ref(), accepted).await,
        Err(TenancyFailure::Forbidden)
    );
    let downgraded_view = authorize_project::<ViewProjectOperationalStatus>(
        replica.as_ref(),
        member_authenticated,
        project_id,
    )
    .await
    .unwrap();
    assert_ne!(
        downgraded_view.authority_revision().organization_generation,
        generation_before
    );

    // Independent replicas serialize concurrent creation for the same target.
    let concurrent_grant = authorize_project::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        project_id,
    )
    .await
    .unwrap();
    let first_create = {
        let persistence = persistence.clone();
        tokio::spawn(async move {
            persistence
                .add_project_role(
                    concurrent_grant,
                    None,
                    AddProjectRoleCommand {
                        assignment_id: ProjectRoleAssignmentId::generate(),
                        membership_id: concurrent_member.id,
                        role: ProjectRole::Operator,
                        idempotency: test_idempotency(0x48),
                    },
                )
                .await
        })
    };
    let second_create = {
        let replica = replica.clone();
        tokio::spawn(async move {
            replica
                .add_project_role(
                    concurrent_grant,
                    None,
                    AddProjectRoleCommand {
                        assignment_id: ProjectRoleAssignmentId::generate(),
                        membership_id: concurrent_member.id,
                        role: ProjectRole::Viewer,
                        idempotency: test_idempotency(0x49),
                    },
                )
                .await
        })
    };
    let (first_create, second_create) = tokio::join!(first_create, second_create);
    let creates = [first_create.unwrap(), second_create.unwrap()];
    assert_eq!(creates.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        creates
            .iter()
            .filter(|result| matches!(result, Err(TenancyFailure::ProjectRoleAssignmentExists)))
            .count(),
        1
    );
    let concurrent_assignment = creates.into_iter().find_map(Result::ok).unwrap().assignment;

    // The same organization lock and assignment revision serialize changes
    // and removals across independent Manager replicas.
    let first_change = {
        let persistence = persistence.clone();
        tokio::spawn(async move {
            persistence
                .change_project_role(
                    concurrent_grant,
                    None,
                    concurrent_assignment.id,
                    concurrent_assignment.revision,
                    ProjectRole::Developer,
                )
                .await
        })
    };
    let second_change = {
        let replica = replica.clone();
        tokio::spawn(async move {
            replica
                .change_project_role(
                    concurrent_grant,
                    None,
                    concurrent_assignment.id,
                    concurrent_assignment.revision,
                    ProjectRole::Developer,
                )
                .await
        })
    };
    let (first_change, second_change) = tokio::join!(first_change, second_change);
    let changes = [first_change.unwrap(), second_change.unwrap()];
    assert_eq!(changes.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        changes
            .iter()
            .filter(|result| matches!(result, Err(TenancyFailure::RevisionConflict)))
            .count(),
        1
    );
    let concurrent_assignment = changes.into_iter().find_map(Result::ok).unwrap();
    let concurrent_authenticated = AuthenticatedUserContext::from_authenticated_session(
        concurrent_identity.user_id,
        CorrelationId::generate(),
    );
    let accepted_assignment_removal = AcceptedAuthorization::from_grant(
        authorize_project::<RequestMerge>(replica.as_ref(), concurrent_authenticated, project_id)
            .await
            .unwrap(),
    );

    let first_remove = {
        let persistence = persistence.clone();
        tokio::spawn(async move {
            persistence
                .remove_project_role(
                    concurrent_grant,
                    None,
                    concurrent_assignment.id,
                    concurrent_assignment.revision,
                )
                .await
        })
    };
    let second_remove = {
        let replica = replica.clone();
        tokio::spawn(async move {
            replica
                .remove_project_role(
                    concurrent_grant,
                    None,
                    concurrent_assignment.id,
                    concurrent_assignment.revision,
                )
                .await
        })
    };
    let (first_remove, second_remove) = tokio::join!(first_remove, second_remove);
    let removals = [first_remove.unwrap(), second_remove.unwrap()];
    assert_eq!(removals.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        removals
            .iter()
            .filter(|result| matches!(result, Err(TenancyFailure::NotFound)))
            .count(),
        1
    );
    let mut assignment_removal_consumer = FakeDelayedMergeConsumer::default();
    assignment_removal_consumer
        .consume(recheck_project(replica.as_ref(), accepted_assignment_removal).await);
    assert_eq!(assignment_removal_consumer.effects, 0);
    assert_eq!(assignment_removal_consumer.audited_forbidden, 1);
    assert_eq!(
        authorize_project::<RequestMerge>(replica.as_ref(), concurrent_authenticated, project_id)
            .await,
        Err(TenancyFailure::NotFound)
    );

    // Force both organization-lock commit orders for assignment versus
    // promotion and removal, then correlate every outcome with durable state.
    let race_admin = authorize_platform_administrator(
        admin_authenticated,
        &admin_identity,
        &allowlist,
        PlatformScope::Organization(organization_id),
    )
    .unwrap();
    let race_reason = AdministrativeReason::new("Forced project-role race verification").unwrap();
    let (promotion_after_assignment_user, promotion_after_assignment_member) =
        create_role_race_member(
            persistence.as_ref(),
            owner,
            10_101,
            "promotion-after-assignment",
            "promotion-after-assignment@example.invalid",
            0x60,
        )
        .await;
    let promotion_after_assignment_id = ProjectRoleAssignmentId::generate();
    let promotion_after_assignment_key = test_idempotency(0x80);
    let generation_before =
        organization_generation(&migration_url, organization_id, admin_identity.user_id).await;
    let (entered, release) = install_organization_lock_barrier(organization_id);
    let assignment_first = {
        let replica = Arc::clone(&replica);
        let grant = authorize_project::<ManageProjectRoleAssignments>(
            persistence.as_ref(),
            owner_authenticated,
            project_id,
        )
        .await
        .unwrap();
        tokio::spawn(async move {
            replica
                .add_project_role(
                    grant,
                    None,
                    AddProjectRoleCommand {
                        assignment_id: promotion_after_assignment_id,
                        membership_id: promotion_after_assignment_member.id,
                        role: ProjectRole::Viewer,
                        idempotency: promotion_after_assignment_key,
                    },
                )
                .await
        })
    };
    tokio::time::timeout(Duration::from_secs(5), entered.wait())
        .await
        .expect("assignment must pause after locking the organization");
    let mut promotion_second = {
        let persistence = Arc::clone(&persistence);
        let reason = race_reason.clone();
        tokio::spawn(async move {
            persistence
                .change_membership_as_admin(
                    race_admin,
                    &reason,
                    promotion_after_assignment_member.id,
                    promotion_after_assignment_member.revision,
                    OrganizationRole::Owner,
                )
                .await
        })
    };
    assert!(
        tokio::time::timeout(Duration::from_millis(250), &mut promotion_second)
            .await
            .is_err(),
        "promotion must block on the assignment transaction's organization lock"
    );
    release.wait().await;
    assignment_first.await.unwrap().unwrap();
    promotion_second.await.unwrap().unwrap();
    assert_role_race_state(
        &migration_url,
        organization_id,
        owner_identity.user_id,
        promotion_after_assignment_member.id,
        promotion_after_assignment_user,
        promotion_after_assignment_id,
        &promotion_after_assignment_key.key_hash,
        RoleRaceStateExpectation {
            membership_role: Some(OrganizationRole::Owner),
            user_state: UserState::Active,
            assignment_role: None,
            idempotency_present: true,
            authorization_generation: generation_before + 2,
            audit: &[
                (
                    "project_role.add",
                    promotion_after_assignment_id.as_uuid(),
                    1,
                ),
                (
                    "project_role.implicit_revoke",
                    promotion_after_assignment_id.as_uuid(),
                    1,
                ),
                (
                    "membership.role_change",
                    promotion_after_assignment_member.id.as_uuid(),
                    1,
                ),
            ],
        },
    )
    .await;

    let (promotion_before_assignment_user, promotion_before_assignment_member) =
        create_role_race_member(
            persistence.as_ref(),
            owner,
            10_102,
            "promotion-before-assignment",
            "promotion-before-assignment@example.invalid",
            0x61,
        )
        .await;
    let promotion_before_assignment_id = ProjectRoleAssignmentId::generate();
    let promotion_before_assignment_key = test_idempotency(0x81);
    let generation_before =
        organization_generation(&migration_url, organization_id, admin_identity.user_id).await;
    let promotion_before_assignment_grant = authorize_project::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        project_id,
    )
    .await
    .unwrap();
    let (entered, release) = install_organization_lock_barrier(organization_id);
    let promotion_first = {
        let persistence = Arc::clone(&persistence);
        let reason = race_reason.clone();
        tokio::spawn(async move {
            persistence
                .change_membership_as_admin(
                    race_admin,
                    &reason,
                    promotion_before_assignment_member.id,
                    promotion_before_assignment_member.revision,
                    OrganizationRole::Owner,
                )
                .await
        })
    };
    tokio::time::timeout(Duration::from_secs(5), entered.wait())
        .await
        .expect("promotion must pause after locking the organization");
    let mut assignment_second = {
        let replica = Arc::clone(&replica);
        tokio::spawn(async move {
            replica
                .add_project_role(
                    promotion_before_assignment_grant,
                    None,
                    AddProjectRoleCommand {
                        assignment_id: promotion_before_assignment_id,
                        membership_id: promotion_before_assignment_member.id,
                        role: ProjectRole::Viewer,
                        idempotency: promotion_before_assignment_key,
                    },
                )
                .await
        })
    };
    assert!(
        tokio::time::timeout(Duration::from_millis(250), &mut assignment_second)
            .await
            .is_err(),
        "assignment must block on the promotion transaction's organization lock"
    );
    release.wait().await;
    promotion_first.await.unwrap().unwrap();
    assert_eq!(
        assignment_second.await.unwrap(),
        Err(TenancyFailure::ProjectRoleNotAssignable)
    );
    assert_role_race_state(
        &migration_url,
        organization_id,
        owner_identity.user_id,
        promotion_before_assignment_member.id,
        promotion_before_assignment_user,
        promotion_before_assignment_id,
        &promotion_before_assignment_key.key_hash,
        RoleRaceStateExpectation {
            membership_role: Some(OrganizationRole::Owner),
            user_state: UserState::Active,
            assignment_role: None,
            idempotency_present: false,
            authorization_generation: generation_before + 1,
            audit: &[
                (
                    "project_role.add",
                    promotion_before_assignment_id.as_uuid(),
                    0,
                ),
                (
                    "project_role.implicit_revoke",
                    promotion_before_assignment_id.as_uuid(),
                    0,
                ),
                (
                    "membership.role_change",
                    promotion_before_assignment_member.id.as_uuid(),
                    1,
                ),
            ],
        },
    )
    .await;

    let (removal_after_assignment_user, removal_after_assignment_member) = create_role_race_member(
        persistence.as_ref(),
        owner,
        10_103,
        "removal-after-assignment",
        "removal-after-assignment@example.invalid",
        0x62,
    )
    .await;
    let removal_after_assignment_id = ProjectRoleAssignmentId::generate();
    let removal_after_assignment_key = test_idempotency(0x82);
    let generation_before =
        organization_generation(&migration_url, organization_id, admin_identity.user_id).await;
    let (entered, release) = install_organization_lock_barrier(organization_id);
    let assignment_first = {
        let persistence = Arc::clone(&persistence);
        let grant = authorize_project::<ManageProjectRoleAssignments>(
            persistence.as_ref(),
            owner_authenticated,
            project_id,
        )
        .await
        .unwrap();
        tokio::spawn(async move {
            persistence
                .add_project_role(
                    grant,
                    None,
                    AddProjectRoleCommand {
                        assignment_id: removal_after_assignment_id,
                        membership_id: removal_after_assignment_member.id,
                        role: ProjectRole::Developer,
                        idempotency: removal_after_assignment_key,
                    },
                )
                .await
        })
    };
    tokio::time::timeout(Duration::from_secs(5), entered.wait())
        .await
        .expect("assignment must pause after locking the organization");
    let mut removal_second = {
        let replica = Arc::clone(&replica);
        let reason = race_reason.clone();
        tokio::spawn(async move {
            replica
                .remove_membership_as_admin(
                    race_admin,
                    &reason,
                    removal_after_assignment_member.id,
                    removal_after_assignment_member.revision,
                )
                .await
        })
    };
    assert!(
        tokio::time::timeout(Duration::from_millis(250), &mut removal_second)
            .await
            .is_err(),
        "removal must block on the assignment transaction's organization lock"
    );
    release.wait().await;
    assignment_first.await.unwrap().unwrap();
    removal_second.await.unwrap().unwrap();
    assert_role_race_state(
        &migration_url,
        organization_id,
        owner_identity.user_id,
        removal_after_assignment_member.id,
        removal_after_assignment_user,
        removal_after_assignment_id,
        &removal_after_assignment_key.key_hash,
        RoleRaceStateExpectation {
            membership_role: None,
            user_state: UserState::Active,
            assignment_role: None,
            idempotency_present: true,
            authorization_generation: generation_before + 2,
            audit: &[
                ("project_role.add", removal_after_assignment_id.as_uuid(), 1),
                (
                    "project_role.implicit_revoke",
                    removal_after_assignment_id.as_uuid(),
                    1,
                ),
                (
                    "membership.remove",
                    removal_after_assignment_member.id.as_uuid(),
                    1,
                ),
            ],
        },
    )
    .await;

    let (removal_before_assignment_user, removal_before_assignment_member) =
        create_role_race_member(
            persistence.as_ref(),
            owner,
            10_104,
            "removal-before-assignment",
            "removal-before-assignment@example.invalid",
            0x63,
        )
        .await;
    let removal_before_assignment_id = ProjectRoleAssignmentId::generate();
    let removal_before_assignment_key = test_idempotency(0x83);
    let generation_before =
        organization_generation(&migration_url, organization_id, admin_identity.user_id).await;
    let removal_before_assignment_grant = authorize_project::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        project_id,
    )
    .await
    .unwrap();
    let (entered, release) = install_organization_lock_barrier(organization_id);
    let removal_first = {
        let persistence = Arc::clone(&persistence);
        let reason = race_reason.clone();
        tokio::spawn(async move {
            persistence
                .remove_membership_as_admin(
                    race_admin,
                    &reason,
                    removal_before_assignment_member.id,
                    removal_before_assignment_member.revision,
                )
                .await
        })
    };
    tokio::time::timeout(Duration::from_secs(5), entered.wait())
        .await
        .expect("removal must pause after locking the organization");
    let mut assignment_second = {
        let replica = Arc::clone(&replica);
        tokio::spawn(async move {
            replica
                .add_project_role(
                    removal_before_assignment_grant,
                    None,
                    AddProjectRoleCommand {
                        assignment_id: removal_before_assignment_id,
                        membership_id: removal_before_assignment_member.id,
                        role: ProjectRole::Developer,
                        idempotency: removal_before_assignment_key,
                    },
                )
                .await
        })
    };
    assert!(
        tokio::time::timeout(Duration::from_millis(250), &mut assignment_second)
            .await
            .is_err(),
        "assignment must block on the removal transaction's organization lock"
    );
    release.wait().await;
    removal_first.await.unwrap().unwrap();
    assert_eq!(
        assignment_second.await.unwrap(),
        Err(TenancyFailure::NotFound)
    );
    assert_role_race_state(
        &migration_url,
        organization_id,
        owner_identity.user_id,
        removal_before_assignment_member.id,
        removal_before_assignment_user,
        removal_before_assignment_id,
        &removal_before_assignment_key.key_hash,
        RoleRaceStateExpectation {
            membership_role: None,
            user_state: UserState::Active,
            assignment_role: None,
            idempotency_present: false,
            authorization_generation: generation_before + 1,
            audit: &[
                (
                    "project_role.add",
                    removal_before_assignment_id.as_uuid(),
                    0,
                ),
                (
                    "project_role.implicit_revoke",
                    removal_before_assignment_id.as_uuid(),
                    0,
                ),
                (
                    "membership.remove",
                    removal_before_assignment_member.id.as_uuid(),
                    1,
                ),
            ],
        },
    )
    .await;

    // Force both target-user-lock commit orders for assignment versus
    // suspension. The winning operation fixes whether an assignment persists.
    let (suspension_after_assignment_user, suspension_after_assignment_member) =
        create_role_race_member(
            persistence.as_ref(),
            owner,
            10_105,
            "suspension-after-assignment",
            "suspension-after-assignment@example.invalid",
            0x64,
        )
        .await;
    let suspension_after_assignment_id = ProjectRoleAssignmentId::generate();
    let suspension_after_assignment_key = test_idempotency(0x84);
    let generation_before =
        organization_generation(&migration_url, organization_id, admin_identity.user_id).await;
    let (entered, release) = install_user_lock_barrier(suspension_after_assignment_user);
    let assignment_first = {
        let replica = Arc::clone(&replica);
        let grant = authorize_project::<ManageProjectRoleAssignments>(
            persistence.as_ref(),
            owner_authenticated,
            project_id,
        )
        .await
        .unwrap();
        tokio::spawn(async move {
            replica
                .add_project_role(
                    grant,
                    None,
                    AddProjectRoleCommand {
                        assignment_id: suspension_after_assignment_id,
                        membership_id: suspension_after_assignment_member.id,
                        role: ProjectRole::Operator,
                        idempotency: suspension_after_assignment_key,
                    },
                )
                .await
        })
    };
    tokio::time::timeout(Duration::from_secs(5), entered.wait())
        .await
        .expect("assignment must pause after locking the target user");
    let mut suspension_second = {
        let persistence = Arc::clone(&persistence);
        tokio::spawn(async move {
            persistence
                .transition_user(
                    global_admin,
                    &AdministrativeReason::new("Suspend after assignment").unwrap(),
                    suspension_after_assignment_user,
                    Revision::new(1).unwrap(),
                    UserState::Suspended,
                    &[10_001],
                )
                .await
        })
    };
    assert!(
        tokio::time::timeout(Duration::from_millis(250), &mut suspension_second)
            .await
            .is_err(),
        "suspension must block on the assignment transaction's target-user lock"
    );
    release.wait().await;
    assignment_first.await.unwrap().unwrap();
    suspension_second.await.unwrap().unwrap();
    assert_role_race_state(
        &migration_url,
        organization_id,
        owner_identity.user_id,
        suspension_after_assignment_member.id,
        suspension_after_assignment_user,
        suspension_after_assignment_id,
        &suspension_after_assignment_key.key_hash,
        RoleRaceStateExpectation {
            membership_role: Some(OrganizationRole::Member),
            user_state: UserState::Suspended,
            assignment_role: Some(ProjectRole::Operator),
            idempotency_present: true,
            authorization_generation: generation_before + 1,
            audit: &[
                (
                    "project_role.add",
                    suspension_after_assignment_id.as_uuid(),
                    1,
                ),
                (
                    "user.suspend",
                    suspension_after_assignment_user.as_uuid(),
                    1,
                ),
            ],
        },
    )
    .await;

    let (suspension_before_assignment_user, suspension_before_assignment_member) =
        create_role_race_member(
            persistence.as_ref(),
            owner,
            10_106,
            "suspension-before-assignment",
            "suspension-before-assignment@example.invalid",
            0x65,
        )
        .await;
    let suspension_before_assignment_id = ProjectRoleAssignmentId::generate();
    let suspension_before_assignment_key = test_idempotency(0x85);
    let generation_before =
        organization_generation(&migration_url, organization_id, admin_identity.user_id).await;
    let (entered, release) = install_user_lock_barrier(suspension_before_assignment_user);
    let suspension_first = {
        let persistence = Arc::clone(&persistence);
        tokio::spawn(async move {
            persistence
                .transition_user(
                    global_admin,
                    &AdministrativeReason::new("Suspend before assignment").unwrap(),
                    suspension_before_assignment_user,
                    Revision::new(1).unwrap(),
                    UserState::Suspended,
                    &[10_001],
                )
                .await
        })
    };
    tokio::time::timeout(Duration::from_secs(5), entered.wait())
        .await
        .expect("suspension must pause after locking the target user");
    let mut assignment_second = {
        let replica = Arc::clone(&replica);
        let grant = authorize_project::<ManageProjectRoleAssignments>(
            persistence.as_ref(),
            owner_authenticated,
            project_id,
        )
        .await
        .unwrap();
        tokio::spawn(async move {
            replica
                .add_project_role(
                    grant,
                    None,
                    AddProjectRoleCommand {
                        assignment_id: suspension_before_assignment_id,
                        membership_id: suspension_before_assignment_member.id,
                        role: ProjectRole::Operator,
                        idempotency: suspension_before_assignment_key,
                    },
                )
                .await
        })
    };
    assert!(
        tokio::time::timeout(Duration::from_millis(250), &mut assignment_second)
            .await
            .is_err(),
        "assignment must block on the suspension transaction's target-user lock"
    );
    release.wait().await;
    suspension_first.await.unwrap().unwrap();
    assert_eq!(
        assignment_second.await.unwrap(),
        Err(TenancyFailure::NotFound)
    );
    assert_role_race_state(
        &migration_url,
        organization_id,
        owner_identity.user_id,
        suspension_before_assignment_member.id,
        suspension_before_assignment_user,
        suspension_before_assignment_id,
        &suspension_before_assignment_key.key_hash,
        RoleRaceStateExpectation {
            membership_role: Some(OrganizationRole::Member),
            user_state: UserState::Suspended,
            assignment_role: None,
            idempotency_present: false,
            authorization_generation: generation_before,
            audit: &[
                (
                    "project_role.add",
                    suspension_before_assignment_id.as_uuid(),
                    0,
                ),
                (
                    "user.suspend",
                    suspension_before_assignment_user.as_uuid(),
                    1,
                ),
            ],
        },
    )
    .await;

    // Promotion implicitly revokes every explicit assignment. Demotion never
    // resurrects one, and a fresh assignment is removed with membership.
    let promoted = persistence
        .change_membership_as_owner(owner, member.id, member.revision, OrganizationRole::Owner)
        .await
        .unwrap();
    assert!(
        authorize_project::<RequestMerge>(persistence.as_ref(), member_authenticated, project_id,)
            .await
            .is_ok()
    );
    let demoted = persistence
        .change_membership_as_owner(
            owner,
            promoted.id,
            promoted.revision,
            OrganizationRole::Member,
        )
        .await
        .unwrap();
    assert_eq!(
        authorize_project::<RequestMerge>(replica.as_ref(), member_authenticated, project_id).await,
        Err(TenancyFailure::NotFound)
    );

    let owner_manage = authorize_project::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        project_id,
    )
    .await
    .unwrap();
    let removal_assignment = persistence
        .add_project_role(
            owner_manage,
            None,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: demoted.id,
                role: ProjectRole::Developer,
                idempotency: test_idempotency(0x4A),
            },
        )
        .await
        .unwrap()
        .assignment;
    let accepted_membership_removal = AcceptedAuthorization::from_grant(
        authorize_project::<RequestMerge>(replica.as_ref(), member_authenticated, project_id)
            .await
            .unwrap(),
    );
    persistence
        .remove_membership_as_owner(owner, demoted.id, demoted.revision)
        .await
        .unwrap();
    let mut membership_removal_consumer = FakeDelayedMergeConsumer::default();
    membership_removal_consumer
        .consume(recheck_project(replica.as_ref(), accepted_membership_removal).await);
    assert_eq!(membership_removal_consumer.effects, 0);
    assert_eq!(membership_removal_consumer.audited_forbidden, 1);
    assert_eq!(
        authorize_project::<RequestMerge>(replica.as_ref(), member_authenticated, project_id).await,
        Err(TenancyFailure::NotFound)
    );
    let readmitted = persistence
        .add_membership_as_owner(
            owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("roles-member@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(0x4B),
            },
        )
        .await
        .unwrap()
        .membership;
    assert_ne!(readmitted.id, demoted.id);
    assert_eq!(
        authorize_project::<RequestMerge>(persistence.as_ref(), member_authenticated, project_id,)
            .await,
        Err(TenancyFailure::NotFound)
    );

    // Suspension is current PostgreSQL authority, not session or process state.
    let owner_manage = authorize_project::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        project_id,
    )
    .await
    .unwrap();
    let suspended_assignment = persistence
        .add_project_role(
            owner_manage,
            None,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: readmitted.id,
                role: ProjectRole::Developer,
                idempotency: test_idempotency(0x4C),
            },
        )
        .await
        .unwrap()
        .assignment;
    let scoped_admin = authorize_platform_administrator(
        admin_authenticated,
        &admin_identity,
        &allowlist,
        PlatformScope::Organization(organization_id),
    )
    .unwrap();
    let reason = AdministrativeReason::new("M2.4 authorization verification").unwrap();
    persistence
        .transition_user(
            global_admin,
            &reason,
            member_identity.user_id,
            Revision::new(1).unwrap(),
            UserState::Suspended,
            &[10_001],
        )
        .await
        .unwrap();
    assert_eq!(
        authorize_project::<RequestMerge>(replica.as_ref(), member_authenticated, project_id).await,
        Err(TenancyFailure::Forbidden)
    );
    assert_eq!(
        persistence
            .change_project_role(
                owner_manage,
                None,
                suspended_assignment.id,
                suspended_assignment.revision,
                ProjectRole::Viewer,
            )
            .await,
        Err(TenancyFailure::NotFound)
    );
    persistence
        .transition_user(
            global_admin,
            &reason,
            member_identity.user_id,
            Revision::new(2).unwrap(),
            UserState::Active,
            &[10_001],
        )
        .await
        .unwrap();

    let suspended_organization = persistence
        .transition_organization(
            scoped_admin,
            &reason,
            Revision::new(1).unwrap(),
            OrganizationState::Suspended,
        )
        .await
        .unwrap();
    assert_eq!(
        authorize_project::<ListProjectRoleAssignments>(
            persistence.as_ref(),
            owner_authenticated,
            project_id,
        )
        .await,
        Err(TenancyFailure::OrganizationSuspended)
    );
    let admin_list = authorize_project_as_admin::<ListProjectRoleAssignments>(
        persistence.as_ref(),
        scoped_admin,
        project_id,
    )
    .await
    .unwrap();
    assert!(
        persistence
            .list_project_roles(admin_list, Some(&reason), None, 100)
            .await
            .unwrap()
            .items
            .iter()
            .any(|item| item.id == suspended_assignment.id)
    );
    let admin_manage = authorize_project_as_admin::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        scoped_admin,
        project_id,
    )
    .await
    .unwrap();
    let suspended_assignment = persistence
        .change_project_role(
            admin_manage,
            Some(&reason),
            suspended_assignment.id,
            suspended_assignment.revision,
            ProjectRole::Viewer,
        )
        .await
        .unwrap();
    persistence
        .transition_organization(
            scoped_admin,
            &reason,
            suspended_organization.revision,
            OrganizationState::Active,
        )
        .await
        .unwrap();

    // A failed audit insert rolls back the protected mutation and generation.
    let owner_manage = authorize_project::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        project_id,
    )
    .await
    .unwrap();
    let before_failed_change = authorize_project::<ViewProjectOperationalStatus>(
        persistence.as_ref(),
        member_authenticated,
        project_id,
    )
    .await
    .unwrap();
    let mut migration = migration_connection(&migration_url).await;
    sqlx::query("REVOKE INSERT ON linex.audit_events FROM linex_runtime")
        .execute(&mut migration)
        .await
        .unwrap();
    assert_eq!(
        persistence
            .change_project_role(
                owner_manage,
                None,
                suspended_assignment.id,
                suspended_assignment.revision,
                ProjectRole::Developer,
            )
            .await,
        Err(TenancyFailure::Unavailable)
    );
    let after_failed_change = authorize_project::<ViewProjectOperationalStatus>(
        replica.as_ref(),
        member_authenticated,
        project_id,
    )
    .await
    .unwrap();
    assert_eq!(
        after_failed_change
            .authority_revision()
            .organization_generation,
        before_failed_change
            .authority_revision()
            .organization_generation
    );
    assert!(matches!(
        after_failed_change.basis(),
        AuthorizationBasis::ProjectRoleAssignment {
            role: ProjectRole::Viewer,
            ..
        }
    ));
    sqlx::query("GRANT INSERT ON linex.audit_events TO linex_runtime")
        .execute(&mut migration)
        .await
        .unwrap();

    // All explicit and implicit changes are project-attributed and contain
    // only safe role/revision metadata.
    sqlx::query("ALTER TABLE linex.audit_events DISABLE ROW LEVEL SECURITY")
        .execute(&mut migration)
        .await
        .unwrap();
    let audit: (i64, i64, i64, bool) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE project_id = $1), \
            count(*) FILTER (WHERE action = 'project_role.implicit_revoke' AND target_id IN ($2, $3)), \
            count(*) FILTER (WHERE action = 'project_role.change' \
                AND effective_scope = 'platform_organization' AND reason IS NOT NULL), \
            bool_and(position('@' in COALESCE(before_state::text, '')) = 0 \
                AND position('@' in COALESCE(after_state::text, '')) = 0) \
         FROM linex.audit_events WHERE project_id IS NOT NULL",
    )
    .bind(project_id.as_uuid())
    .bind(removal_assignment.id.as_uuid())
    .bind(assignment.assignment.id.as_uuid())
    .fetch_one(&mut migration)
    .await
    .unwrap();
    assert!(audit.0 >= 6);
    assert_eq!(audit.1, 2);
    assert!(audit.2 >= 1);
    assert!(audit.3);
    sqlx::query("ALTER TABLE linex.audit_events ENABLE ROW LEVEL SECURITY")
        .execute(&mut migration)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE linex.audit_events FORCE ROW LEVEL SECURITY")
        .execute(&mut migration)
        .await
        .unwrap();
    drop(migration);

    // Cross-tenant project/assignment identifiers remain non-enumerating for
    // ordinary and incorrectly scoped administrator lookups.
    assert_eq!(
        authorize_project::<RequestMerge>(
            persistence.as_ref(),
            member_authenticated,
            other_project_id,
        )
        .await,
        Err(TenancyFailure::NotFound)
    );
    assert_eq!(
        authorize_project_as_admin::<ListProjectRoleAssignments>(
            persistence.as_ref(),
            scoped_admin,
            other_project_id,
        )
        .await,
        Err(TenancyFailure::NotFound)
    );
    let no_context_projects: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM linex.projects), \
            (SELECT count(*) FROM linex.project_role_assignments)",
    )
    .fetch_one(persistence.test_pool())
    .await
    .unwrap();
    assert_eq!(no_context_projects, (0, 0));
    assert_context_cleared(&persistence).await;

    replica.close().await;
    persistence.close().await;
    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
#[allow(
    clippy::too_many_lines,
    reason = "one real-database scenario verifies the coupled M2.5 RLS and projection boundary"
)]
async fn postgres_m2_5_contract() {
    let runtime_url = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    let migration_url = required_test_url("LINEX_TEST_DATABASE_MIGRATION_URL");

    // Migration 8 upgrades a populated schema 7 without rewriting completed
    // history or losing identity and tenant rows.
    reset_schema(&migration_url).await;
    let upgrade_user = UserId::generate();
    let mut upgrade = migration_connection(&migration_url).await;
    embedded_migrator()
        .run_direct(Some(7), &mut upgrade, false)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO linex.users (id, created_at, lifecycle_state, revision, updated_at) \
         VALUES ($1, transaction_timestamp(), 'active', 1, transaction_timestamp())",
    )
    .bind(upgrade_user.as_uuid())
    .execute(&mut upgrade)
    .await
    .unwrap();
    let global_rls_before: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_catalog.pg_class class \
         JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
         WHERE namespace.nspname = 'linex' \
           AND class.relname IN ('users', 'github_identities', 'github_verified_emails', \
             'oauth_authorization_attempts', 'oauth_completion_results', 'sessions', \
             'oauth_rate_limit_buckets') \
           AND class.relrowsecurity",
    )
    .fetch_one(&mut upgrade)
    .await
    .unwrap();
    assert_eq!(global_rls_before, 0);
    drop(upgrade);
    migrate(&runtime_url, &migration_url).await;
    let mut upgraded = migration_connection(&migration_url).await;
    let upgrade_state: (i64, i64, i64) = sqlx::query_as(
        "SELECT \
           (SELECT count(*) FROM linex._sqlx_migrations WHERE version = 8 AND success), \
           (SELECT count(*) FROM linex.users WHERE id = $1), \
           (SELECT count(*) FROM pg_catalog.pg_class class \
              JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
              WHERE namespace.nspname = 'linex' AND class.relkind = 'r' \
                AND class.relname <> '_sqlx_migrations' \
                AND class.relrowsecurity AND class.relforcerowsecurity)",
    )
    .bind(upgrade_user.as_uuid())
    .fetch_one(&mut upgraded)
    .await
    .unwrap();
    assert_eq!(upgrade_state, (1, 1, 88));
    drop(upgraded);

    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
    let persistence = Arc::new(
        PostgresPersistence::connect_lazy(
            runtime_options(&runtime_url),
            RuntimePoolConfig::new(2).unwrap(),
        )
        .unwrap(),
    );

    let admin_identity = persistence
        .resolve_and_refresh(provider_identity(
            20_001,
            "rls-admin",
            Some(("rls-admin@example.invalid", true)),
        ))
        .await
        .unwrap();
    let owner_identity = persistence
        .resolve_and_refresh(provider_identity(
            20_002,
            "rls-owner",
            Some(("rls-owner@example.invalid", true)),
        ))
        .await
        .unwrap();
    let viewer_identity = persistence
        .resolve_and_refresh(provider_identity(
            20_003,
            "rls-viewer",
            Some(("rls-viewer@example.invalid", true)),
        ))
        .await
        .unwrap();
    let developer_identity = persistence
        .resolve_and_refresh(provider_identity(
            20_004,
            "rls-developer",
            Some(("rls-developer@example.invalid", true)),
        ))
        .await
        .unwrap();
    let operator_identity = persistence
        .resolve_and_refresh(provider_identity(
            20_005,
            "rls-operator",
            Some(("rls-operator@example.invalid", true)),
        ))
        .await
        .unwrap();
    let unassigned_identity = persistence
        .resolve_and_refresh(provider_identity(
            20_006,
            "rls-unassigned",
            Some(("rls-unassigned@example.invalid", true)),
        ))
        .await
        .unwrap();
    let outsider_identity = persistence
        .resolve_and_refresh(provider_identity(
            20_007,
            "rls-outsider",
            Some(("rls-outsider@example.invalid", true)),
        ))
        .await
        .unwrap();
    let other_owner_identity = persistence
        .resolve_and_refresh(provider_identity(
            20_008,
            "rls-other-owner",
            Some(("rls-other-owner@example.invalid", true)),
        ))
        .await
        .unwrap();

    let allowlist = BTreeSet::from([20_001_i64]);
    let admin_authenticated = AuthenticatedUserContext::from_authenticated_session(
        admin_identity.user_id,
        CorrelationId::generate(),
    );
    let global_admin = authorize_platform_administrator(
        admin_authenticated,
        &admin_identity,
        &allowlist,
        PlatformScope::Global,
    )
    .unwrap();
    let organization_a = OrganizationId::generate();
    let organization_b = OrganizationId::generate();
    persistence
        .create_organization(
            global_admin,
            CreateOrganizationCommand {
                organization_id: organization_a,
                display_name: OrganizationName::new("RLS organization A").unwrap(),
                first_membership_id: MembershipId::generate(),
                first_owner_email: NormalizedEmail::new("rls-owner@example.invalid").unwrap(),
                idempotency: test_idempotency(0x71),
            },
        )
        .await
        .unwrap();
    persistence
        .create_organization(
            global_admin,
            CreateOrganizationCommand {
                organization_id: organization_b,
                display_name: OrganizationName::new("RLS organization B").unwrap(),
                first_membership_id: MembershipId::generate(),
                first_owner_email: NormalizedEmail::new("rls-other-owner@example.invalid").unwrap(),
                idempotency: test_idempotency(0x72),
            },
        )
        .await
        .unwrap();
    let owner_authenticated = AuthenticatedUserContext::from_authenticated_session(
        owner_identity.user_id,
        CorrelationId::generate(),
    );
    let owner = authorize_organization_owner(
        authorize_organization_member(
            owner_authenticated,
            organization_a,
            persistence
                .membership_authorization(owner_authenticated, organization_a)
                .await
                .unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    let mut members = Vec::new();
    for (identity, email, key) in [
        (&viewer_identity, "rls-viewer@example.invalid", 0x73),
        (&developer_identity, "rls-developer@example.invalid", 0x74),
        (&operator_identity, "rls-operator@example.invalid", 0x75),
        (&unassigned_identity, "rls-unassigned@example.invalid", 0x76),
    ] {
        let member = persistence
            .add_membership_as_owner(
                owner,
                AddMembershipCommand {
                    membership_id: MembershipId::generate(),
                    email: NormalizedEmail::new(email).unwrap(),
                    role: OrganizationRole::Member,
                    idempotency: test_idempotency(key),
                },
            )
            .await
            .unwrap()
            .membership;
        assert_eq!(member.user_id, identity.user_id);
        members.push(member);
    }

    // Seeing another member's identity projection must never authorize tenant
    // code to mutate that member's global identity or lifecycle state.
    let mut tenant_identity_write = begin_test_context(
        persistence.test_pool(),
        "tenant",
        organization_a.to_string(),
        viewer_identity.user_id.to_string(),
        "",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    sqlx::query(
        "SELECT pg_catalog.set_config(\
            'linex.eligible_email', 'rls-developer@example.invalid', true\
        )",
    )
    .execute(&mut *tenant_identity_write)
    .await
    .unwrap();
    let lifecycle_update = sqlx::query(
        "UPDATE linex.users SET lifecycle_state = 'suspended', revision = revision + 1, \
            updated_at = transaction_timestamp(), suspended_at = transaction_timestamp() \
         WHERE id = $1",
    )
    .bind(developer_identity.user_id.as_uuid())
    .execute(&mut *tenant_identity_write)
    .await;
    assert!(lifecycle_update.is_err());
    tenant_identity_write.rollback().await.unwrap();

    let mut tenant_identity_write = begin_test_context(
        persistence.test_pool(),
        "tenant",
        organization_a.to_string(),
        viewer_identity.user_id.to_string(),
        "",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    sqlx::query(
        "SELECT pg_catalog.set_config(\
            'linex.eligible_email', 'rls-developer@example.invalid', true\
        )",
    )
    .execute(&mut *tenant_identity_write)
    .await
    .unwrap();
    let identity_update =
        sqlx::query("UPDATE linex.github_identities SET login = 'tenant-write' WHERE user_id = $1")
            .bind(developer_identity.user_id.as_uuid())
            .execute(&mut *tenant_identity_write)
            .await
            .unwrap();
    let email_delete = sqlx::query(
        "DELETE FROM linex.github_verified_emails \
         WHERE user_id = $1 AND normalized_email = 'rls-developer@example.invalid'",
    )
    .bind(developer_identity.user_id.as_uuid())
    .execute(&mut *tenant_identity_write)
    .await
    .unwrap();
    assert_eq!(
        (
            identity_update.rows_affected(),
            email_delete.rows_affected()
        ),
        (0, 0)
    );
    tenant_identity_write.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    let mut identity_verification =
        begin_test_identity_context(persistence.test_pool(), "identity_refresh")
            .await
            .unwrap();
    let unchanged_identity: (String, i64, String, i64) = sqlx::query_as(
        "SELECT users.lifecycle_state, users.revision, identity.login, \
            (SELECT count(*) FROM linex.github_verified_emails email \
             WHERE email.user_id = users.id \
               AND email.normalized_email = 'rls-developer@example.invalid') \
         FROM linex.users users \
         JOIN linex.github_identities identity ON identity.user_id = users.id \
         WHERE users.id = $1",
    )
    .bind(developer_identity.user_id.as_uuid())
    .fetch_one(&mut *identity_verification)
    .await
    .unwrap();
    assert_eq!(
        unchanged_identity,
        ("active".to_owned(), 1, "rls-developer".to_owned(), 1)
    );
    identity_verification.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    let project_a = ProjectId::generate();
    let project_a_second = ProjectId::generate();
    let project_b = ProjectId::generate();
    let mut fixtures = migration_connection(&migration_url).await;
    sqlx::query("ALTER TABLE linex.projects DISABLE ROW LEVEL SECURITY")
        .execute(&mut fixtures)
        .await
        .unwrap();
    for (project_id, organization_id, creator) in [
        (project_a, organization_a, owner_identity.user_id),
        (project_a_second, organization_a, owner_identity.user_id),
        (project_b, organization_b, other_owner_identity.user_id),
    ] {
        sqlx::query(
            "INSERT INTO linex.projects (id, organization_id, created_by_user_id, created_at, display_name, lifecycle_state, revision, updated_at, grant_generation) \
             VALUES ($1, $2, $3, transaction_timestamp(), 'Project fixture', 'draft', 1, transaction_timestamp(), 1)",
        )
        .bind(project_id.as_uuid())
        .bind(organization_id.as_uuid())
        .bind(creator.as_uuid())
        .execute(&mut fixtures)
        .await
        .unwrap();
    }
    sqlx::query("ALTER TABLE linex.projects ENABLE ROW LEVEL SECURITY")
        .execute(&mut fixtures)
        .await
        .unwrap();
    sqlx::query("ALTER TABLE linex.projects FORCE ROW LEVEL SECURITY")
        .execute(&mut fixtures)
        .await
        .unwrap();
    drop(fixtures);

    let owner_manage = authorize_project::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        project_a,
    )
    .await
    .unwrap();
    let mut assignments = Vec::new();
    for (member, role, key) in [
        (&members[0], ProjectRole::Viewer, 0x77),
        (&members[1], ProjectRole::Developer, 0x78),
        (&members[2], ProjectRole::Operator, 0x79),
    ] {
        assignments.push(
            persistence
                .add_project_role(
                    owner_manage,
                    None,
                    AddProjectRoleCommand {
                        assignment_id: ProjectRoleAssignmentId::generate(),
                        membership_id: member.id,
                        role,
                        idempotency: test_idempotency(key),
                    },
                )
                .await
                .unwrap()
                .assignment,
        );
    }

    for (identity, expected_projects, expected_assignments) in [
        (&owner_identity, 2_i64, 0_i64),
        (&viewer_identity, 1, 1),
        (&developer_identity, 1, 1),
        (&operator_identity, 1, 1),
        (&unassigned_identity, 0, 0),
        (&outsider_identity, 0, 0),
    ] {
        let mut user_self = begin_test_context(
            persistence.test_pool(),
            "user_self",
            String::new(),
            identity.user_id.to_string(),
            "",
            String::new(),
            CorrelationId::generate().to_string(),
        )
        .await
        .unwrap();
        let visible: (i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM linex.projects), \
                (SELECT count(*) FROM linex.project_role_assignments), \
                (SELECT count(*) FROM linex.projects WHERE id = $1)",
        )
        .bind(project_b.as_uuid())
        .fetch_one(&mut *user_self)
        .await
        .unwrap();
        assert_eq!(visible, (expected_projects, expected_assignments, 0));
        user_self.commit().await.unwrap();
        assert_context_cleared(&persistence).await;
    }

    let mut plan_context = begin_test_context(
        persistence.test_pool(),
        "user_self",
        String::new(),
        viewer_identity.user_id.to_string(),
        "",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    sqlx::query("SET LOCAL enable_seqscan = off")
        .execute(&mut *plan_context)
        .await
        .unwrap();
    let membership_plan = sqlx::query_scalar::<_, String>(
        "EXPLAIN (FORMAT TEXT) SELECT 1 FROM linex.organization_memberships \
         WHERE organization_id = $1 AND user_id = $2",
    )
    .bind(organization_a.as_uuid())
    .bind(viewer_identity.user_id.as_uuid())
    .fetch_all(&mut *plan_context)
    .await
    .unwrap()
    .join("\n");
    assert!(membership_plan.contains("organization_memberships_user_unique"));
    let assignment_plan = sqlx::query_scalar::<_, String>(
        "EXPLAIN (FORMAT TEXT) SELECT 1 FROM linex.project_role_assignments \
         WHERE project_id = $1 AND organization_membership_id = $2",
    )
    .bind(project_a.as_uuid())
    .bind(members[0].id.as_uuid())
    .fetch_all(&mut *plan_context)
    .await
    .unwrap()
    .join("\n");
    assert!(assignment_plan.contains("project_role_assignments_membership_project_unique"));
    plan_context.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    let viewer_authenticated = AuthenticatedUserContext::from_authenticated_session(
        viewer_identity.user_id,
        CorrelationId::generate(),
    );
    let developer_authenticated = AuthenticatedUserContext::from_authenticated_session(
        developer_identity.user_id,
        CorrelationId::generate(),
    );
    let operator_authenticated = AuthenticatedUserContext::from_authenticated_session(
        operator_identity.user_id,
        CorrelationId::generate(),
    );
    let viewer_grant = authorize_project::<ViewProjectOperationalStatus>(
        persistence.as_ref(),
        viewer_authenticated,
        project_a,
    )
    .await
    .unwrap();
    let viewer_projection = persistence.viewer_project(viewer_grant).await.unwrap();
    assert_eq!(viewer_projection.project_id, project_a);
    assert_eq!(
        authorize_project::<linex_application::ViewProjectSourceContent>(
            persistence.as_ref(),
            viewer_authenticated,
            project_a,
        )
        .await,
        Err(TenancyFailure::Forbidden)
    );
    for authenticated in [developer_authenticated, operator_authenticated] {
        let grant = authorize_project::<linex_application::ViewProjectSourceContent>(
            persistence.as_ref(),
            authenticated,
            project_a,
        )
        .await
        .unwrap();
        assert_eq!(
            persistence
                .developer_project(grant)
                .await
                .unwrap()
                .project_id,
            project_a
        );
    }
    for authenticated in [
        AuthenticatedUserContext::from_authenticated_session(
            unassigned_identity.user_id,
            CorrelationId::generate(),
        ),
        AuthenticatedUserContext::from_authenticated_session(
            outsider_identity.user_id,
            CorrelationId::generate(),
        ),
    ] {
        assert_eq!(
            authorize_project::<ViewProjectOperationalStatus>(
                persistence.as_ref(),
                authenticated,
                project_a,
            )
            .await,
            Err(TenancyFailure::NotFound)
        );
    }
    assert_eq!(
        authorize_project::<ViewProjectOperationalStatus>(
            persistence.as_ref(),
            viewer_authenticated,
            project_b,
        )
        .await,
        Err(TenancyFailure::NotFound)
    );

    let mut manager = begin_test_context(
        persistence.test_pool(),
        "tenant",
        organization_a.to_string(),
        String::new(),
        "manager",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let manager_visible: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM linex.projects), (SELECT count(*) FROM linex.users)",
    )
    .fetch_one(&mut *manager)
    .await
    .unwrap();
    assert_eq!(manager_visible, (2, 0));
    manager.commit().await.unwrap();

    let mut scoped_admin = begin_test_context(
        persistence.test_pool(),
        "platform_organization",
        organization_a.to_string(),
        String::new(),
        "",
        admin_identity.user_id.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let scoped_visible: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM linex.projects), \
            (SELECT count(*) FROM linex.projects WHERE id = $1)",
    )
    .bind(project_b.as_uuid())
    .fetch_one(&mut *scoped_admin)
    .await
    .unwrap();
    assert_eq!(scoped_visible, (2, 0));
    scoped_admin.commit().await.unwrap();

    let mut global = begin_test_context(
        persistence.test_pool(),
        "platform_global",
        String::new(),
        String::new(),
        "",
        admin_identity.user_id.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let global_visible: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM linex.organizations), \
            (SELECT count(*) FROM linex.projects)",
    )
    .fetch_one(&mut *global)
    .await
    .unwrap();
    assert_eq!(global_visible, (2, 0));
    global.commit().await.unwrap();

    let mut malformed_email_context = begin_test_context(
        persistence.test_pool(),
        "platform_global",
        String::new(),
        String::new(),
        "",
        admin_identity.user_id.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    sqlx::query(
        "SELECT pg_catalog.set_config('linex.eligible_email', ' leading@example.invalid', true)",
    )
    .execute(&mut *malformed_email_context)
    .await
    .unwrap();
    let malformed_email_visible: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.users")
        .fetch_one(&mut *malformed_email_context)
        .await
        .unwrap();
    assert_eq!(malformed_email_visible, 0);
    malformed_email_context.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    let mut malformed = begin_test_context(
        persistence.test_pool(),
        "tenant",
        "not-an-organization".to_owned(),
        viewer_identity.user_id.to_string(),
        "",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM linex.projects")
            .fetch_one(&mut *malformed)
            .await
            .unwrap(),
        0
    );
    malformed.commit().await.unwrap();

    let mut missing_operation = begin_test_context(
        persistence.test_pool(),
        "identity_bootstrap",
        String::new(),
        String::new(),
        "",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM linex.users")
            .fetch_one(&mut *missing_operation)
            .await
            .unwrap(),
        0
    );
    missing_operation.commit().await.unwrap();
    let mut identity_refresh =
        begin_test_identity_context(persistence.test_pool(), "identity_refresh")
            .await
            .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM linex.users")
            .fetch_one(&mut *identity_refresh)
            .await
            .unwrap(),
        8
    );
    identity_refresh.commit().await.unwrap();

    let mut stale = begin_test_context(
        persistence.test_pool(),
        "user_self",
        String::new(),
        viewer_identity.user_id.to_string(),
        "",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    sqlx::query("SELECT pg_catalog.set_config('linex.context_mode', 'platform_global', true)")
        .execute(&mut *stale)
        .await
        .unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM linex.organizations")
            .fetch_one(&mut *stale)
            .await
            .unwrap(),
        0
    );
    stale.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    let owner_manage = authorize_project::<ManageProjectRoleAssignments>(
        persistence.as_ref(),
        owner_authenticated,
        project_a,
    )
    .await
    .unwrap();
    persistence
        .remove_project_role(
            owner_manage,
            None,
            assignments[0].id,
            assignments[0].revision,
        )
        .await
        .unwrap();
    assert_eq!(
        authorize_project::<ViewProjectOperationalStatus>(
            persistence.as_ref(),
            viewer_authenticated,
            project_a,
        )
        .await,
        Err(TenancyFailure::NotFound)
    );

    let reason = AdministrativeReason::new("M2.5 RLS suspension verification").unwrap();
    persistence
        .transition_user(
            global_admin,
            &reason,
            developer_identity.user_id,
            Revision::new(1).unwrap(),
            UserState::Suspended,
            &[20_001],
        )
        .await
        .unwrap();
    assert_eq!(
        authorize_project::<ViewProjectOperationalStatus>(
            persistence.as_ref(),
            developer_authenticated,
            project_a,
        )
        .await,
        Err(TenancyFailure::Forbidden)
    );
    let mut suspended = begin_test_context(
        persistence.test_pool(),
        "user_self",
        String::new(),
        developer_identity.user_id.to_string(),
        "",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let suspended_visible: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM linex.organizations), \
            (SELECT count(*) FROM linex.projects), \
            (SELECT count(*) FROM linex.project_role_assignments)",
    )
    .fetch_one(&mut *suspended)
    .await
    .unwrap();
    assert_eq!(suspended_visible, (0, 0, 0));
    suspended.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    let mut stale_tenant = begin_test_context(
        persistence.test_pool(),
        "tenant",
        organization_a.to_string(),
        developer_identity.user_id.to_string(),
        "",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let stale_tenant_visible: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM linex.organizations), \
            (SELECT count(*) FROM linex.organization_memberships), \
            (SELECT count(*) FROM linex.projects), \
            (SELECT count(*) FROM linex.project_role_assignments)",
    )
    .fetch_one(&mut *stale_tenant)
    .await
    .unwrap();
    assert_eq!(stale_tenant_visible, (0, 0, 0, 0));
    stale_tenant.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    let scoped_admin = authorize_platform_administrator(
        admin_authenticated,
        &admin_identity,
        &allowlist,
        PlatformScope::Organization(organization_a),
    )
    .unwrap();
    persistence
        .transition_organization(
            scoped_admin,
            &AdministrativeReason::new("M2.5 trusted Manager suspension verification").unwrap(),
            Revision::new(1).unwrap(),
            OrganizationState::Suspended,
        )
        .await
        .unwrap();
    let mut suspended_manager = begin_test_context(
        persistence.test_pool(),
        "tenant",
        organization_a.to_string(),
        String::new(),
        "manager",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let suspended_manager_visible: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM linex.organizations), \
            (SELECT count(*) FROM linex.organization_memberships), \
            (SELECT count(*) FROM linex.projects), \
            (SELECT count(*) FROM linex.project_role_assignments)",
    )
    .fetch_one(&mut *suspended_manager)
    .await
    .unwrap();
    assert_eq!(suspended_manager_visible, (0, 0, 0, 0));
    suspended_manager.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    persistence.close().await;
    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
}
