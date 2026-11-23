//! Runtime-role ingestion qualification against the setup fixture.
use super::*;
use linex_application::{
    AuthFailure, ProtocolSecret, SecureRandom, TenantContext,
    connections::limiter::{RatePolicy, RequestPriority},
    plane_ingestion::{
        PlaneDeliveryProcessor, PlaneEligibilityProcessor, PlaneEligibilityRepository,
        PlaneEligibilityService, PlaneIngestionService, PlaneWorkKind, PlaneWorkLease,
        PlaneWorkRepository, PlaneWorkRoute, TicketReadFactory,
    },
    ports::providers::*,
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[path = "../../../../tests/contract/providers/webhook_objects.rs"]
mod objects;
use objects::{WebhookObjects, failure, metadata};

const ITEM: &str = "b5000000-0000-4000-8000-000000000001";
const ITEM_B: &str = "b5000000-0000-4000-8000-000000000002";

struct Verifier;
impl TicketWebhookVerifier for Verifier {
    fn verify_webhook_delivery(
        &self,
        secret: &ProtocolSecret,
        delivery: &str,
        _: &str,
        signature: &str,
        body: &[u8],
        project: &ExternalId,
    ) -> Result<TicketWebhookDelivery, ProviderFailure> {
        assert_eq!(secret.expose(), b"synthetic-setup-webhook-secret");
        if signature != "fixture-verified" {
            return Err(failure(
                FailureKind::Denied,
                Operation::TicketWebhookVerify,
                ProviderKind::Ticket,
            ));
        }
        let body_value: serde_json::Value = serde_json::from_slice(body).unwrap();
        Ok(TicketWebhookDelivery {
            delivery_id: ExternalId::new(delivery).unwrap(),
            event_id: None,
            format: TicketWebhookFormat::Legacy,
            kind: TicketEventKind::ItemUpdated,
            project_id: Some(project.clone()),
            work_item_id: Some(ExternalId::new(body_value["id"].as_str().unwrap()).unwrap()),
            comment: None,
            body_sha256: Sha256::digest(body).into(),
        })
    }
}

#[derive(Default)]
struct Random(AtomicU64);
impl SecureRandom for Random {
    fn bytes(&self, length: usize) -> Result<ProtocolSecret, AuthFailure> {
        let next = self.0.fetch_add(1, Ordering::Relaxed).to_le_bytes();
        Ok(ProtocolSecret::new(
            next.into_iter().cycle().take(length).collect(),
        ))
    }
}

struct TicketOracle {
    trigger: ExternalId,
    open: AtomicBool,
    has_trigger: AtomicBool,
    reads: AtomicU64,
}

#[derive(Default)]
struct HeldClaim(Mutex<Option<(TenantContext, PlaneWorkLease)>>);
impl PlaneEligibilityProcessor for HeldClaim {
    fn process(
        &self,
        context: TenantContext,
        lease: PlaneWorkLease,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            assert!(self.0.lock().unwrap().replace((context, lease)).is_none());
            Ok(())
        })
    }
}
struct Factory(Arc<TicketOracle>);
struct Ticket {
    oracle: Arc<TicketOracle>,
    access: Arc<dyn TicketRequestAccess>,
}
impl TicketReadFactory for Factory {
    fn create(
        &self,
        access: Arc<dyn TicketRequestAccess>,
    ) -> Result<Arc<dyn TicketProvider>, ProviderFailure> {
        Ok(Arc::new(Ticket {
            oracle: self.0.clone(),
            access,
        }))
    }
}
impl TicketProvider for Ticket {
    fn read_work_item<'a>(
        &'a self,
        context: TenantContext,
        resource: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<WorkItem>> {
        Box::pin(async move {
            let permit = self
                .access
                .authorize(context, &resource.scope, RequestPriority::Routine)
                .await?;
            assert_eq!(permit.credential.expose(), b"synthetic-setup-api-key");
            self.access.recheck(context, &resource.scope).await?;
            let open = self.oracle.open.load(Ordering::SeqCst);
            self.oracle.reads.fetch_add(1, Ordering::SeqCst);
            self.access
                .observe(permit.reservation, RateObservation::default(), false)
                .await?;
            Ok(Observation {
                value: WorkItem {
                    resource: resource.clone(),
                    title: UntrustedText::new("Independent synthetic title").unwrap(),
                    description: Some(
                        UntrustedText::new("Independent synthetic description").unwrap(),
                    ),
                    labels: if self.oracle.has_trigger.load(Ordering::SeqCst) {
                        vec![self.oracle.trigger.clone()]
                    } else {
                        vec![]
                    },
                    assignees: vec![],
                    state: if open {
                        WorkItemState::Open
                    } else {
                        WorkItemState::Canceled
                    },
                    observation: ObservationIdentity {
                        delivery_id: None,
                        resource_version: None,
                        provider_updated_at: None,
                    },
                },
                metadata: metadata(Operation::TicketRead, ProviderKind::Ticket),
            })
        })
    }
    fn list_work_items<'a>(
        &'a self,
        _: TenantContext,
        _: &'a ResourceScope,
        _: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<WorkItem>>> {
        panic!("Plane eligibility must perform an exact work-item read")
    }
    fn post_comment(
        &self,
        _: TenantContext,
        _: CommentRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        panic!("Plane eligibility does not write provider state")
    }
    fn observe_comment<'a>(
        &'a self,
        _: TenantContext,
        _: &'a Resource,
        _: linex_domain::ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        panic!("Plane eligibility does not observe comments")
    }
}

fn intake(
    p: Arc<PostgresPersistence>,
    raw: Arc<WebhookObjects>,
    random: Arc<Random>,
) -> PlaneIngestionService {
    PlaneIngestionService {
        routing: p.clone(),
        repository: p,
        encryption: Arc::new(external::Encryption),
        verifier: Arc::new(Verifier),
        objects: raw,
        random,
    }
}
fn processor(
    p: Arc<PostgresPersistence>,
    raw: Arc<WebhookObjects>,
    oracle: Arc<TicketOracle>,
) -> PlaneDeliveryProcessor {
    PlaneDeliveryProcessor {
        queue: p.clone(),
        eligibility: Arc::new(eligibility(p, oracle)),
        objects: raw,
    }
}

fn eligibility(p: Arc<PostgresPersistence>, oracle: Arc<TicketOracle>) -> PlaneEligibilityService {
    PlaneEligibilityService {
        repository: p,
        encryption: Arc::new(external::Encryption),
        factory: Arc::new(Factory(oracle)),
        rate_policy: RatePolicy::new(1000, 1, 60).unwrap(),
    }
}

async fn ingest(
    service: &PlaneIngestionService,
    hash: [u8; 32],
    number: u8,
    item: &str,
    changed: bool,
) -> Result<(), TenancyFailure> {
    let delivery = format!("b4000000-0000-4000-8000-0000000000{number:02}");
    let body = serde_json::json!({"id":item,"independent_read_required":true,"changed":changed})
        .to_string();
    service
        .ingest(
            hash,
            CorrelationId::generate(),
            WebhookProbe {
                delivery_id: &delivery,
                event: "issue",
                signature: "fixture-verified",
                body: body.as_bytes(),
            },
        )
        .await
}

async fn set_lifecycle(migration: &str, project: ProjectId, state: &str) {
    // Qualify the production intake and task path where an enabled project
    // represents the future prerequisite validators' sanctioned outcome.
    let mut c = migration_connection(migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.projects DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.project_provider_mappings DISABLE ROW LEVEL SECURITY").await.unwrap();
    sqlx::query("UPDATE linex.projects SET lifecycle_state=$2 WHERE id=$1")
        .bind(project.as_uuid())
        .bind(state)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE linex.project_provider_mappings SET lifecycle_state=$2 WHERE project_id=$1",
    )
    .bind(project.as_uuid())
    .bind(state)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.execute("SET CONSTRAINTS ALL IMMEDIATE; ALTER TABLE linex.projects ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.project_provider_mappings ENABLE ROW LEVEL SECURITY").await.unwrap();
    tx.commit().await.unwrap();
}

async fn stats(migration: &str, project: ProjectId) -> (i64, i64, i64, i64) {
    let mut c = migration_connection(migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.tasks DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_events DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.plane_ingested_deliveries DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.audit_events DISABLE ROW LEVEL SECURITY").await.unwrap();
    let result = sqlx::query_as(
        "SELECT (SELECT count(*) FROM linex.tasks WHERE project_id=$1),
                (SELECT count(*) FROM linex.task_events WHERE project_id=$1 AND origin='plane' AND delivery_id IS NOT NULL),
                (SELECT count(*) FROM linex.plane_ingested_deliveries WHERE project_id=$1 AND accepted_at IS NOT NULL),
                (SELECT count(*) FROM linex.audit_events WHERE project_id=$1 AND actor_type='system' AND action='workflow.task_create')",
    ).bind(project.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();
    result
}

async fn assert_trigger_cancellation(migration: &str, project: ProjectId) {
    let mut c = migration_connection(migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.tasks DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_events DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_transition_intents DISABLE ROW LEVEL SECURITY").await.unwrap();
    let state: (String,String,String) = sqlx::query_as(
        "SELECT t.lifecycle_state,e.reason_code,i.kind FROM linex.tasks t
         JOIN linex.task_events e ON (e.organization_id,e.project_id,e.task_id,e.revision)=
              (t.organization_id,t.project_id,t.id,t.revision)
         JOIN linex.task_transition_intents i ON (i.organization_id,i.project_id,i.task_id,i.task_revision)=
              (t.organization_id,t.project_id,t.id,t.revision)
         WHERE t.project_id=$1 AND t.plane_work_item_id=$2 AND e.origin='plane' AND e.delivery_id IS NOT NULL",
    ).bind(project.as_uuid()).bind(ITEM).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(
        state,
        (
            "canceled".into(),
            "trigger_removed".into(),
            "plane_clear_transient".into()
        )
    );
    tx.rollback().await.unwrap();
}

async fn move_job_deadlines(migration: &str, project: ProjectId, stale: Option<PlaneWorkLease>) {
    let mut c = migration_connection(migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.plane_ingestion_queue DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query(
        "UPDATE linex.plane_ingestion_queue
         SET available_at=transaction_timestamp()-INTERVAL '1 second',
             lease_until=CASE WHEN lease_until IS NULL THEN NULL ELSE transaction_timestamp()-INTERVAL '1 second' END
         WHERE project_id=$1 AND kind='eligibility' AND finished_at IS NULL
           AND (lease_until IS NULL OR delivery_id=$2)",
    )
    .bind(project.as_uuid()).bind(stale.map(|lease| lease.route.delivery.as_uuid()))
    .execute(&mut *tx).await.unwrap();
    tx.execute("ALTER TABLE linex.plane_ingestion_queue ENABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

async fn expire_raw(migration: &str, project: ProjectId) {
    let mut c = migration_connection(migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.plane_ingested_deliveries DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.plane_ingestion_queue DISABLE ROW LEVEL SECURITY").await.unwrap();
    sqlx::query(
        "WITH expired AS (
           UPDATE linex.plane_ingested_deliveries
           SET reserved_at=transaction_timestamp()-INTERVAL '169 hours',
               raw_expires_at=transaction_timestamp()-INTERVAL '1 hour',
               accepted_at=transaction_timestamp()-INTERVAL '168 hours'
           WHERE project_id=$1 AND delivery_id = (
               SELECT delivery_id FROM linex.plane_ingested_deliveries WHERE project_id=$1 ORDER BY reserved_at,delivery_id LIMIT 1)
           RETURNING organization_id,project_id,delivery_id,raw_expires_at)
         UPDATE linex.plane_ingestion_queue q SET available_at=expired.raw_expires_at FROM expired
         WHERE q.organization_id=expired.organization_id AND q.project_id=expired.project_id
           AND q.delivery_id=expired.delivery_id AND q.kind='raw_expiry'",
    ).bind(project.as_uuid()).execute(&mut *tx).await.unwrap();
    tx.execute("ALTER TABLE linex.plane_ingested_deliveries ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.plane_ingestion_queue ENABLE ROW LEVEL SECURITY").await.unwrap();
    tx.commit().await.unwrap();
}

async fn assert_claim_and_raw_scope(
    store: &PostgresPersistence,
    foreign_organization: OrganizationId,
    context: TenantContext,
    original: PlaneWorkRoute,
) {
    let raw = PlaneWorkRoute {
        kind: PlaneWorkKind::RawExpiry,
        ..original
    };
    assert!(store.claim_work(context, raw).await.unwrap().is_none());
    let foreign_route = PlaneWorkRoute {
        organization: foreign_organization,
        ..original
    };
    assert!(store.claim_work(context, foreign_route).await.is_err());

    let mut dispatch = crate::context::begin_plane_dispatch(&store.pool)
        .await
        .unwrap();
    let grants: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM linex.plane_ingestion_queue WHERE delivery_id=$1),
                (SELECT count(raw_key) FROM linex.plane_ingested_deliveries WHERE delivery_id=$1)",
    )
    .bind(original.delivery.as_uuid())
    .fetch_one(&mut *dispatch)
    .await
    .unwrap();
    assert_eq!(grants, (2, 0));
    dispatch.commit().await.unwrap();

    for (route, mismatch, visible_routes) in [(raw, false, 1), (original, true, 0)] {
        let mut work = crate::context::begin_plane_work(&store.pool, context, route)
            .await
            .unwrap();
        if mismatch {
            sqlx::query("SELECT pg_catalog.set_config('linex.organization_id',$1,true)")
                .bind(foreign_organization.to_string())
                .execute(&mut *work)
                .await
                .unwrap();
        }
        let visible: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM linex.plane_ingestion_queue WHERE delivery_id=$1),
                    (SELECT count(raw_key) FROM linex.plane_ingested_deliveries WHERE delivery_id=$1)",
        )
        .bind(route.delivery.as_uuid())
        .fetch_one(&mut *work)
        .await
        .unwrap();
        assert_eq!(visible, (visible_routes, 0));
        work.commit().await.unwrap();
    }
}

async fn suspend_organization(migration: &str, organization: OrganizationId, suspended: bool) {
    let mut c = migration_connection(migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.organizations DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query(
        "UPDATE linex.organizations SET lifecycle_state=$2,
             suspended_at=CASE WHEN $2='suspended' THEN clock_timestamp() END
         WHERE id=$1",
    )
    .bind(organization.as_uuid())
    .bind(if suspended { "suspended" } else { "active" })
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.execute("ALTER TABLE linex.organizations ENABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

async fn task_audit_rollback(
    first: &Arc<PostgresPersistence>,
    peer: &PlaneDeliveryProcessor,
    raw: &Arc<WebhookObjects>,
    oracle: &Arc<TicketOracle>,
    migration: &str,
    project: ProjectId,
) {
    let held = Arc::new(HeldClaim::default());
    PlaneDeliveryProcessor {
        queue: first.clone(),
        eligibility: held.clone(),
        objects: raw.clone(),
    }
    .poll_once()
    .await
    .unwrap();
    let (context, lease) = held.0.lock().unwrap().unwrap();
    let mut c = migration_connection(migration).await;
    sqlx::query(
        "ALTER TABLE linex.audit_events ADD CONSTRAINT fixture_reject_ingestion_audit
         CHECK (action<>'workflow.task_create' OR actor_system IS DISTINCT FROM 'manager') NOT VALID",
    ).execute(&mut c).await.unwrap();
    let result = eligibility(first.clone(), oracle.clone())
        .process(context, lease)
        .await;
    sqlx::query("ALTER TABLE linex.audit_events DROP CONSTRAINT fixture_reject_ingestion_audit")
        .execute(&mut c)
        .await
        .unwrap();
    assert_eq!(result, Err(TenancyFailure::Unavailable));
    assert_eq!(stats(migration, project).await, (2, 3, 7, 2));
    move_job_deadlines(migration, project, Some(lease)).await;
    peer.poll_once().await.unwrap();
    assert_eq!(stats(migration, project).await, (3, 4, 7, 3));
}

#[allow(
    clippy::too_many_lines,
    reason = "one fixture shares the qualified setup and two independent connection pools"
)]
pub(super) async fn run(
    first: Arc<PostgresPersistence>,
    second: Arc<PostgresPersistence>,
    migration: &str,
    grant: Grant,
    owner: OrganizationOwnerContext,
    foreign_organization: OrganizationId,
    trigger: ExternalId,
) {
    let project = grant.scope().project_id().unwrap();
    let hash = Sha256::digest(
        ProjectWebhookRepository::webhook(first.as_ref(), grant)
            .await
            .unwrap()
            .locator
            .unwrap()
            .bytes(),
    )
    .into();
    let raw = Arc::new(WebhookObjects::default());
    let random = Arc::new(Random::default());
    let a = intake(first.clone(), raw.clone(), random.clone());
    let b = intake(second.clone(), raw.clone(), random);
    let oracle = Arc::new(TicketOracle {
        trigger,
        open: true.into(),
        has_trigger: true.into(),
        reads: 0.into(),
    });
    set_lifecycle(migration, project, "enabled").await;

    raw.fail_next.store(true, Ordering::SeqCst);
    assert_eq!(
        ingest(&a, hash, 1, ITEM, false).await,
        Err(TenancyFailure::Unavailable)
    );
    assert_eq!(stats(migration, project).await, (0, 0, 0, 0));
    assert_eq!(raw.count(), 0);

    let (exact, conflict) = tokio::join!(
        ingest(&b, hash, 1, ITEM, false),
        ingest(&a, hash, 1, ITEM, true)
    );
    assert_eq!(exact, Ok(()));
    assert_eq!(conflict, Err(TenancyFailure::Forbidden));
    let (replay_a, replay_b) = tokio::join!(
        ingest(&a, hash, 1, ITEM, false),
        ingest(&b, hash, 1, ITEM, false)
    );
    assert_eq!((replay_a, replay_b), (Ok(()), Ok(())));
    assert_eq!(raw.count(), 1);
    assert_eq!(stats(migration, project).await, (0, 0, 1, 0));
    assert_eq!(ingest(&a, hash, 2, ITEM, false).await, Ok(()));

    let first_consumer = processor(first.clone(), raw.clone(), oracle.clone());
    let second_consumer = processor(second.clone(), raw.clone(), oracle.clone());
    let (a, b) = tokio::join!(first_consumer.poll_once(), second_consumer.poll_once());
    assert_eq!((a, b), (Ok(()), Ok(())));
    assert_eq!(stats(migration, project).await, (1, 1, 2, 1));
    assert!(oracle.reads.load(Ordering::SeqCst) > 0);
    move_job_deadlines(migration, project, None).await;
    first_consumer.poll_once().await.unwrap();

    oracle.open.store(false, Ordering::SeqCst);
    // The payload claims nothing about current eligibility. Reversed intake
    // order and distinct delivery IDs cannot resurrect an independently closed item.
    let a = intake(first.clone(), raw.clone(), Arc::new(Random(100.into())));
    assert_eq!(ingest(&a, hash, 4, ITEM_B, true).await, Ok(()));
    assert_eq!(ingest(&a, hash, 3, ITEM_B, false).await, Ok(()));
    second_consumer.poll_once().await.unwrap();
    assert_eq!(stats(migration, project).await, (1, 1, 4, 1));

    oracle.open.store(true, Ordering::SeqCst);
    oracle.has_trigger.store(false, Ordering::SeqCst);
    assert_eq!(ingest(&a, hash, 5, ITEM, false).await, Ok(()));
    first_consumer.poll_once().await.unwrap();
    assert_trigger_cancellation(migration, project).await;
    oracle.has_trigger.store(true, Ordering::SeqCst);
    assert_eq!(stats(migration, project).await, (1, 2, 5, 1));

    // Simulate a replica stopping after its durable claim and before any read.
    assert_eq!(ingest(&a, hash, 6, ITEM_B, false).await, Ok(()));
    let held = Arc::new(HeldClaim::default());
    PlaneDeliveryProcessor {
        queue: first.clone(),
        eligibility: held.clone(),
        objects: raw.clone(),
    }
    .poll_once()
    .await
    .unwrap();
    let (old_context, old_lease) = held.0.lock().unwrap().unwrap();
    assert_claim_and_raw_scope(&second, foreign_organization, old_context, old_lease.route).await;
    second_consumer.poll_once().await.unwrap();
    assert_eq!(stats(migration, project).await, (1, 2, 6, 1));
    move_job_deadlines(migration, project, Some(old_lease)).await;
    second_consumer.poll_once().await.unwrap();
    assert_eq!(stats(migration, project).await, (2, 3, 6, 2));
    assert_eq!(
        first.read_target(old_context, old_lease).await.unwrap_err(),
        TenancyFailure::Forbidden
    );

    expire_raw(migration, project).await;
    second_consumer.poll_once().await.unwrap();
    assert_eq!(raw.count(), 5);
    assert_eq!(ingest(&a, hash, 1, ITEM, false).await, Ok(()));
    assert_eq!(
        raw.count(),
        5,
        "expired raw objects are never restored by replay"
    );

    let item_c = "b5000000-0000-4000-8000-000000000003";
    assert_eq!(ingest(&a, hash, 7, item_c, false).await, Ok(()));
    task_audit_rollback(&first, &second_consumer, &raw, &oracle, migration, project).await;
    let item_d = "b5000000-0000-4000-8000-000000000004";
    assert_eq!(ingest(&a, hash, 8, item_d, false).await, Ok(()));
    let read_count = oracle.reads.load(Ordering::SeqCst);
    let org = grant.scope().organization_id();
    suspend_organization(migration, org, true).await;
    assert_eq!(
        ingest(&a, hash, 9, item_d, false).await,
        Err(TenancyFailure::Forbidden)
    );
    first_consumer.poll_once().await.unwrap();
    assert_eq!(oracle.reads.load(Ordering::SeqCst), read_count);
    assert_eq!(stats(migration, project).await, (3, 4, 8, 3));
    suspend_organization(migration, org, false).await;
    assert_eq!(ingest(&a, hash, 9, item_d, false).await, Ok(()));
    secret(second.as_ref(), grant, 76).await;
    first_consumer.poll_once().await.unwrap();
    assert_eq!(oracle.reads.load(Ordering::SeqCst), read_count);
    assert_eq!(stats(migration, project).await, (3, 4, 9, 3));

    let mut ordinary = crate::context::begin_member(&first.pool, owner.member())
        .await
        .unwrap();
    let visible: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM linex.plane_ingested_deliveries WHERE project_id=$1),
                (SELECT count(*) FROM linex.plane_ingestion_queue WHERE project_id=$1)",
    )
    .bind(project.as_uuid())
    .fetch_one(&mut *ordinary)
    .await
    .unwrap();
    assert_eq!(visible, (0, 0));
    ordinary.commit().await.unwrap();
    set_lifecycle(migration, project, "draft").await;
}
