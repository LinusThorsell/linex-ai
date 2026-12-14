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
                    list_metadata: linex_application::workflow::queries::TicketListMetadata {
                        author: Some(ExternalId::new("synthetic-plane-author").unwrap()),
                        priority: Some(linex_application::workflow::queries::TicketPriority::High),
                    },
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
    let state: (String,String,String,Option<String>) = sqlx::query_as(
        "SELECT t.lifecycle_state,e.reason_code,i.kind,t.work_item_eligibility FROM linex.tasks t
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
            "plane_clear_transient".into(),
            Some("ineligible".into()),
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

async fn expire_browser_proof(
    migration: &str,
    organization: OrganizationId,
    project: ProjectId,
    id: linex_domain::TaskId,
    verdict: &str,
) {
    let mut c = migration_connection(migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.tasks NO FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let changed = sqlx::query(
        "UPDATE linex.tasks SET work_item_eligibility_at=clock_timestamp()-INTERVAL '3 minutes'
         WHERE organization_id=$1 AND project_id=$2 AND id=$3
           AND work_item_eligibility=$4 AND work_item_metadata_at IS NULL",
    )
    .bind(organization.as_uuid())
    .bind(project.as_uuid())
    .bind(id.as_uuid())
    .bind(verdict)
    .execute(&mut *tx)
    .await
    .unwrap()
    .rows_affected();
    assert_eq!(changed, 1);
    tx.execute("ALTER TABLE linex.tasks FORCE ROW LEVEL SECURITY")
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
    assert_eq!(stats(migration, project).await, (2, 2, 4, 2));
    move_job_deadlines(migration, project, Some(lease)).await;
    peer.poll_once().await.unwrap();
    assert_eq!(stats(migration, project).await, (3, 3, 4, 3));
}

pub(super) struct Fixture<'a> {
    first: Arc<PostgresPersistence>,
    second: Arc<PostgresPersistence>,
    migration: &'a str,
    grant: Grant,
    hash: [u8; 32],
    raw: Arc<WebhookObjects>,
    oracle: Arc<TicketOracle>,
}

impl<'a> Fixture<'a> {
    pub(super) async fn new(
        first: Arc<PostgresPersistence>,
        second: Arc<PostgresPersistence>,
        migration: &'a str,
        grant: Grant,
        trigger: ExternalId,
    ) -> Self {
        let hash = Sha256::digest(
            ProjectWebhookRepository::webhook(first.as_ref(), grant)
                .await
                .unwrap()
                .locator
                .unwrap()
                .bytes(),
        )
        .into();
        set_lifecycle(migration, grant.scope().project_id().unwrap(), "enabled").await;
        Self {
            first,
            second,
            migration,
            grant,
            hash,
            raw: Arc::new(WebhookObjects::default()),
            oracle: Arc::new(TicketOracle {
                trigger,
                open: true.into(),
                has_trigger: true.into(),
                reads: 0.into(),
            }),
        }
    }

    pub(super) async fn verify_delivery(
        self,
        owner: OrganizationOwnerContext,
        foreign_organization: OrganizationId,
    ) {
        let Self {
            first,
            second,
            migration,
            grant,
            hash,
            raw,
            oracle,
        } = self;
        let project = grant.scope().project_id().unwrap();
        let random = Arc::new(Random::default());
        let a = intake(first.clone(), raw.clone(), random.clone());
        let b = intake(second.clone(), raw.clone(), random);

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
        let (first_poll, second_poll) =
            tokio::join!(first_consumer.poll_once(), second_consumer.poll_once());
        assert_eq!((first_poll, second_poll), (Ok(()), Ok(())));
        assert_eq!(stats(migration, project).await, (1, 1, 2, 1));
        assert!(oracle.reads.load(Ordering::SeqCst) > 0);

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
        assert_claim_and_raw_scope(&second, foreign_organization, old_context, old_lease.route)
            .await;
        second_consumer.poll_once().await.unwrap();
        assert_eq!(stats(migration, project).await, (1, 1, 3, 1));
        move_job_deadlines(migration, project, Some(old_lease)).await;
        second_consumer.poll_once().await.unwrap();
        assert_eq!(stats(migration, project).await, (2, 2, 3, 2));
        assert_eq!(
            first.read_target(old_context, old_lease).await.unwrap_err(),
            TenancyFailure::Forbidden
        );

        expire_raw(migration, project).await;
        second_consumer.poll_once().await.unwrap();
        assert_eq!(raw.count(), 2);
        assert_eq!(ingest(&a, hash, 1, ITEM, false).await, Ok(()));
        assert_eq!(
            raw.count(),
            2,
            "expired raw objects are never restored by replay"
        );

        let item_c = "b5000000-0000-4000-8000-000000000003";
        assert_eq!(ingest(&a, hash, 7, item_c, false).await, Ok(()));
        task_audit_rollback(&first, &second_consumer, &raw, &oracle, migration, project).await;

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
    }

    pub(super) async fn verify_task_lifecycle(self, owner: OrganizationOwnerContext) {
        let Self {
            first,
            second,
            migration,
            grant,
            hash,
            raw,
            oracle,
        } = self;
        let project = grant.scope().project_id().unwrap();
        let a = intake(first.clone(), raw.clone(), Arc::new(Random::default()));
        let first_consumer = processor(first.clone(), raw.clone(), oracle.clone());
        let second_consumer = processor(second.clone(), raw, oracle.clone());

        assert_eq!(ingest(&a, hash, 1, ITEM, false).await, Ok(()));
        first_consumer.poll_once().await.unwrap();
        accept_browser_start(
            &first,
            &second,
            owner,
            project,
            migration,
            (&a, hash, &first_consumer),
            None,
        )
        .await;

        oracle.open.store(false, Ordering::SeqCst);
        // Reversed intake order and distinct delivery IDs cannot resurrect
        // an independently closed item.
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

        // Qualify a new queued task through the normal delivery path before
        // replacing its setup observation and rotating the webhook secret.
        assert_eq!(ingest(&a, hash, 6, ITEM_B, false).await, Ok(()));
        second_consumer.poll_once().await.unwrap();
        assert_eq!(stats(migration, project).await, (2, 3, 6, 2));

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
        assert_eq!(stats(migration, project).await, (2, 3, 7, 2));
        suspend_organization(migration, org, false).await;
        assert_eq!(ingest(&a, hash, 9, item_d, false).await, Ok(()));
        newer_setup_invalidates_ticket(&first, &second, grant, owner).await;
        secret(second.as_ref(), grant, 76).await;
        first_consumer.poll_once().await.unwrap();
        assert_eq!(oracle.reads.load(Ordering::SeqCst), read_count);
        assert_eq!(stats(migration, project).await, (2, 3, 8, 2));
        monitor_without_current_setup(
            &first,
            &second,
            owner,
            project,
            (&a, hash, &first_consumer),
            &oracle,
        )
        .await;
        set_lifecycle(migration, project, "draft").await;
    }

    pub(super) async fn verify_browser_refresh(self, owner: OrganizationOwnerContext) {
        let Self {
            first,
            second,
            migration,
            grant,
            hash,
            raw,
            oracle,
        } = self;
        let project = grant.scope().project_id().unwrap();
        let http_contract = std::env::var_os("LINEX_TEST_TASK_HTTP_CONTRACT")
            .expect("the browser refresh harness supplies the Manager test binary");
        let a = intake(first.clone(), raw.clone(), Arc::new(Random::default()));
        assert_eq!(ingest(&a, hash, 1, ITEM, false).await, Ok(()));
        let consumer = processor(first.clone(), raw, oracle.clone());
        consumer.poll_once().await.unwrap();
        accept_browser_start(
            &first,
            &second,
            owner,
            project,
            migration,
            (&a, hash, &consumer),
            Some((&oracle.trigger, &http_contract)),
        )
        .await;
    }
}

async fn newer_setup_invalidates_ticket(
    first: &PostgresPersistence,
    second: &PostgresPersistence,
    configurator: Grant,
    owner: OrganizationOwnerContext,
) {
    use linex_application::{
        StartTask, ViewProjectSourceContent,
        workflow::{
            CommandRecord, WorkflowFailure,
            operations::BrowserTaskOperations,
            queries::{TaskPageQuery, TaskPageSize, TaskQueries},
            transitions::CommandFacts,
        },
    };
    use linex_domain::{
        DomainEventId,
        workflow::{TaskCommandKind, TaskLifecycle, WorkflowOrigin, task::BranchRecovery},
    };

    let project = configurator.scope().project_id().unwrap();
    let actor = AuthenticatedUserContext::from_authenticated_session(
        owner.user_id(),
        CorrelationId::generate(),
    );
    let source = authorize_project::<ViewProjectSourceContent>(second, actor, project)
        .await
        .unwrap();
    let start_grant = authorize_project::<StartTask>(second, actor, project)
        .await
        .unwrap();
    let tasks = second
        .list_tasks(
            owner.member(),
            TaskPageQuery {
                project: Some(project),
                lifecycle: Some(TaskLifecycle::Queued),
                author: None,
                search: Some(ITEM_B.into()),
                after: None,
                size: TaskPageSize::new(1).unwrap(),
            },
        )
        .await
        .unwrap();
    let task = tasks.items[0].status;
    let before = second.developer_task(source, task.id).await.unwrap().task;
    let kind = TaskCommandKind::Continue;
    assert!(before.allowed_actions.contains(&kind));
    assert_qualified_setup_time(second, source.tenant_context(), project, task.id).await;

    let next = start(first, configurator, 78).await;
    assert_eq!(next.state, SetupOperationState::Pending);
    assert_eq!(start(second, configurator, 78).await.id, next.id);
    let after = second.developer_task(source, task.id).await.unwrap().task;
    assert_eq!(after.operational, before.operational);
    assert!(!after.allowed_actions.contains(&kind));
    assert_eq!(
        second
            .execute_browser_command(
                start_grant,
                CommandRecord {
                    id: DomainEventId::generate(),
                    task_id: task.id,
                    origin: WorkflowOrigin::Ui,
                    kind,
                    expected_revision: task.revision,
                    source_id: "superseded-setup-continue".into(),
                    source_version: Some("browser-v1".into()),
                    delivery_id: None,
                    provider_actor_id: None,
                    fingerprint: [11; 32],
                    instruction: None,
                    head_sha: None,
                },
                task.lifecycle,
                CommandFacts {
                    ticket: None,
                    branch: BranchRecovery::Unknown
                }
            )
            .await,
        Err(WorkflowFailure::PrerequisiteUnavailable)
    );
}

async fn monitor_without_current_setup(
    first: &PostgresPersistence,
    second: &PostgresPersistence,
    owner: OrganizationOwnerContext,
    project: ProjectId,
    (intake, hash, consumer): (&PlaneIngestionService, [u8; 32], &PlaneDeliveryProcessor),
    oracle: &TicketOracle,
) {
    use linex_application::{
        StartTask, ViewProjectSourceContent,
        workflow::{
            CommandRecord, WorkflowFailure,
            operations::BrowserTaskOperations,
            queries::{TaskPageQuery, TaskPageSize, TaskQueries},
            transitions::CommandFacts,
        },
    };
    use linex_domain::{
        DomainEventId,
        workflow::{TaskCommandKind, TaskLifecycle, WorkflowOrigin, task::BranchRecovery},
    };

    let actor = AuthenticatedUserContext::from_authenticated_session(
        owner.user_id(),
        CorrelationId::generate(),
    );
    let source = authorize_project::<ViewProjectSourceContent>(second, actor, project)
        .await
        .unwrap();
    let grant = authorize_project::<StartTask>(first, actor, project)
        .await
        .unwrap();
    let page = second
        .list_tasks(
            owner.member(),
            TaskPageQuery {
                project: Some(project),
                lifecycle: Some(TaskLifecycle::Queued),
                author: None,
                search: Some(ITEM_B.into()),
                after: None,
                size: TaskPageSize::new(1).unwrap(),
            },
        )
        .await
        .unwrap();
    let [task] = page.items.as_slice() else {
        panic!("one task from the previously qualified delivery");
    };
    let before = second.developer_task(source, task.status.id).await.unwrap();
    let action = TaskCommandKind::Continue;
    assert!(!before.task.allowed_actions.contains(&action));

    // The new delivery uses the rotated secret. The older verified label ID
    // still authorizes lifecycle monitoring while setup remains unqualified.
    let reads = oracle.reads.load(Ordering::SeqCst);
    assert_eq!(ingest(intake, hash, 11, ITEM_B, false).await, Ok(()));
    consumer.poll_once().await.unwrap();
    assert_eq!(oracle.reads.load(Ordering::SeqCst), reads + 1);
    let monitored = second.developer_task(source, task.status.id).await.unwrap();
    assert!(!monitored.task.allowed_actions.contains(&action));
    assert_eq!(monitored.task.operational, before.task.operational);
    let command = CommandRecord {
        id: DomainEventId::generate(),
        task_id: task.status.id,
        expected_revision: task.status.revision,
        origin: WorkflowOrigin::Ui,
        kind: action,
        source_id: "monitoring-only-continue".into(),
        source_version: Some("browser-v1".into()),
        delivery_id: None,
        provider_actor_id: None,
        fingerprint: [10; 32],
        instruction: None,
        head_sha: None,
    };
    assert_eq!(
        first
            .execute_browser_command(
                grant,
                command,
                TaskLifecycle::Queued,
                CommandFacts {
                    ticket: None,
                    branch: BranchRecovery::Unknown,
                }
            )
            .await,
        Err(WorkflowFailure::PrerequisiteUnavailable)
    );

    oracle.has_trigger.store(false, Ordering::SeqCst);
    assert_eq!(ingest(intake, hash, 12, ITEM_B, false).await, Ok(()));
    consumer.poll_once().await.unwrap();
    assert_eq!(oracle.reads.load(Ordering::SeqCst), reads + 2);
    let canceled = second.developer_task(source, task.status.id).await.unwrap();
    assert_eq!(
        canceled.task.operational.status.lifecycle,
        TaskLifecycle::Canceled
    );
}

async fn accept_browser_start(
    first: &PostgresPersistence,
    second: &PostgresPersistence,
    owner: OrganizationOwnerContext,
    project: ProjectId,
    migration: &str,
    (intake, hash, consumer): (&PlaneIngestionService, [u8; 32], &PlaneDeliveryProcessor),
    refresh: Option<(&ExternalId, &std::ffi::OsStr)>,
) {
    use linex_application::{
        StartTask, ViewProjectSourceContent,
        workflow::{
            CommandRecord,
            operations::{BrowserTaskOperations, CommandProgress, TaskOperationQueries},
            queries::{TaskPageQuery, TaskPageSize, TaskQueries},
            transitions::CommandFacts,
        },
    };
    use linex_domain::{
        DomainEventId,
        workflow::{TaskCommandKind, TaskLifecycle, WorkflowOrigin, task::BranchRecovery},
    };

    let actor = AuthenticatedUserContext::from_authenticated_session(
        owner.user_id(),
        CorrelationId::generate(),
    );
    let grant = authorize_project::<StartTask>(first, actor, project)
        .await
        .unwrap();
    let source = authorize_project::<ViewProjectSourceContent>(second, actor, project)
        .await
        .unwrap();
    let tasks = second
        .list_tasks(
            owner.member(),
            TaskPageQuery {
                project: Some(project),
                lifecycle: Some(TaskLifecycle::Queued),
                author: Some("synthetic-plane-author".into()),
                search: Some(ITEM.into()),
                after: None,
                size: TaskPageSize::new(1).unwrap(),
            },
        )
        .await
        .unwrap();
    let task = &tasks.items[0];
    assert_eq!(task.title.as_deref(), Some("Independent synthetic title"));
    let details = second.developer_task(source, task.status.id).await.unwrap();
    assert_eq!(
        details.task.author.as_deref(),
        Some("synthetic-plane-author")
    );
    let action = TaskCommandKind::Continue;
    assert!(details.task.allowed_actions.contains(&action));
    assert_qualified_setup_time(second, source.tenant_context(), project, task.status.id).await;
    expire_browser_proof(
        migration,
        owner.organization_id(),
        project,
        task.status.id,
        "eligible",
    )
    .await;
    let expired = second.developer_task(source, task.status.id).await.unwrap();
    assert!(!expired.task.allowed_actions.contains(&action));
    assert_eq!(ingest(intake, hash, 10, ITEM, false).await, Ok(()));
    consumer.poll_once().await.unwrap();
    let renewed = second.developer_task(source, task.status.id).await.unwrap();
    assert!(renewed.task.allowed_actions.contains(&action));
    assert_eq!(renewed.task.operational, details.task.operational);

    if let Some((trigger, executable)) = refresh {
        qualify_browser_refresh(first, migration, owner, task.status, trigger, executable).await;
        return;
    }

    let operation = DomainEventId::generate();
    let accepted = first
        .execute_browser_command(
            grant,
            CommandRecord {
                id: operation,
                task_id: task.status.id,
                expected_revision: task.status.revision,
                origin: WorkflowOrigin::Ui,
                kind: TaskCommandKind::Continue,
                source_id: "verified-plane-continue".into(),
                source_version: Some("browser-v1".into()),
                delivery_id: None,
                provider_actor_id: None,
                fingerprint: [9; 32],
                instruction: None,
                head_sha: None,
            },
            TaskLifecycle::Queued,
            CommandFacts {
                ticket: None,
                branch: BranchRecovery::Unknown,
            },
        )
        .await
        .unwrap();
    assert_eq!(accepted.command_id, operation);
    let read = second
        .task_operation(source, task.status.id, operation)
        .await
        .unwrap();
    assert_eq!(read.progress, CommandProgress::Pending);
}

async fn qualify_browser_refresh(
    repository: &PostgresPersistence,
    migration: &str,
    owner: OrganizationOwnerContext,
    task: linex_application::workflow::TaskStatus,
    trigger: &ExternalId,
    executable: &std::ffi::OsStr,
) {
    let project = task.project_id;
    let org = owner.organization_id();
    expire_browser_proof(migration, org, project, task.id, "eligible").await;
    let developer =
        browser_refresh_actor(repository, owner, project, ProjectRole::Developer, 230).await;
    let viewer = browser_refresh_actor(repository, owner, project, ProjectRole::Viewer, 232).await;
    let connection =
        verify_refresh_credential_scope(repository, owner, task, developer, viewer).await;
    set_refresh_budget(repository, owner, connection, true).await;
    qualify_http_refresh(
        executable,
        owner,
        task.id,
        trigger,
        (developer, viewer),
        "limited",
    )
    .await;
    set_refresh_budget(repository, owner, connection, false).await;
    qualify_http_refresh(
        executable,
        owner,
        task.id,
        trigger,
        (developer, viewer),
        "ineligible",
    )
    .await;
    expire_browser_proof(migration, org, project, task.id, "ineligible").await;
    qualify_http_refresh(
        executable,
        owner,
        task.id,
        trigger,
        (developer, viewer),
        "accepted",
    )
    .await;
    assert_refresh_audit(migration, org, project, task.id, developer).await;
}

async fn browser_refresh_actor(
    repository: &PostgresPersistence,
    owner: OrganizationOwnerContext,
    project: ProjectId,
    role: ProjectRole,
    idempotency: u8,
) -> UserId {
    let name = format!("refresh-{}", role.as_str());
    let email = format!("{name}@example.invalid");
    let identity = repository
        .resolve_and_refresh(provider_identity(
            37000 + i64::from(idempotency),
            &name,
            Some((&email, true)),
        ))
        .await
        .unwrap();
    let membership = repository
        .add_membership_as_owner(
            owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new(&email).unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(idempotency),
            },
        )
        .await
        .unwrap()
        .membership;
    let roles = authorize_project::<ManageProjectRoleAssignments>(
        repository,
        AuthenticatedUserContext::from_authenticated_session(
            owner.user_id(),
            CorrelationId::generate(),
        ),
        project,
    )
    .await
    .unwrap();
    repository
        .add_project_role(
            roles,
            None,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: membership.id,
                role,
                idempotency: test_idempotency(idempotency + 1),
            },
        )
        .await
        .unwrap();
    identity.user_id
}

async fn verify_refresh_credential_scope(
    repository: &PostgresPersistence,
    owner: OrganizationOwnerContext,
    task: linex_application::workflow::TaskStatus,
    developer: UserId,
    viewer: UserId,
) -> uuid::Uuid {
    use linex_application::{
        CsrfToken, SessionIssue, SessionIssuer, SessionVerifierHash, ViewProjectOperationalStatus,
    };
    use linex_domain::SessionId;

    let mut owner_tx = crate::context::begin_member(&repository.pool, owner.member())
        .await
        .unwrap();
    let (connection, version): (uuid::Uuid, uuid::Uuid) = sqlx::query_as(
        "SELECT c.id,c.current_version_id FROM linex.tasks t JOIN linex.plane_connections c
            ON (c.organization_id,c.id)=(t.organization_id,t.plane_connection_id)
         WHERE t.organization_id=$1 AND t.project_id=$2 AND t.id=$3",
    )
    .bind(owner.organization_id().as_uuid())
    .bind(task.project_id.as_uuid())
    .bind(task.id.as_uuid())
    .fetch_one(&mut *owner_tx)
    .await
    .unwrap();
    owner_tx.commit().await.unwrap();
    for (user, permitted) in [(developer, true), (viewer, false)] {
        let grant = authorize_project::<ViewProjectOperationalStatus>(
            repository,
            AuthenticatedUserContext::from_authenticated_session(user, CorrelationId::generate()),
            task.project_id,
        )
        .await
        .unwrap();
        let session = SessionId::generate();
        let verifier = SessionVerifierHash::new([if permitted { 0x74 } else { 0x76 }; 32]);
        repository
            .issue(SessionIssue {
                id: session,
                user_id: user,
                verifier_hash: verifier,
                csrf_token: CsrfToken::new([0x75; 32]),
            })
            .await
            .unwrap();
        let mut tx = crate::context::begin_active_tenant(&repository.pool, grant.tenant_context())
            .await
            .unwrap();
        sqlx::query(
            "SELECT set_config('linex.browser_plane_task',$1,true),
                            set_config('linex.browser_plane_task_revision',$2,true),
                            set_config('linex.browser_plane_credential',$3,true),
                            set_config('linex.browser_plane_session',$4,true)",
        )
        .bind(task.id.to_string())
        .bind(task.revision.get().to_string())
        .bind(version.to_string())
        .bind(session.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
        assert_eq!(
            visible_refresh_credential(&mut tx, owner.organization_id(), connection, version).await,
            0
        );
        sqlx::query("SELECT set_config('linex.browser_plane_verifier',encode($1,'hex'),true)")
            .bind(verifier.expose().as_slice())
            .execute(&mut *tx)
            .await
            .unwrap();
        assert_eq!(
            visible_refresh_credential(&mut tx, owner.organization_id(), connection, version).await,
            i64::from(permitted)
        );
        sqlx::query("SELECT set_config('linex.browser_plane_task_revision','999',true)")
            .execute(&mut *tx)
            .await
            .unwrap();
        assert_eq!(
            visible_refresh_credential(&mut tx, owner.organization_id(), connection, version).await,
            0
        );
        tx.rollback().await.unwrap();
    }
    connection
}

async fn set_refresh_budget(
    repository: &PostgresPersistence,
    owner: OrganizationOwnerContext,
    connection: uuid::Uuid,
    blocked: bool,
) {
    let mut tx = crate::context::begin_member(&repository.pool, owner.member())
        .await
        .unwrap();
    let changed = sqlx::query("UPDATE linex.plane_connection_limits SET remaining=0,
         blocked_until=clock_timestamp()+(CASE WHEN $3 THEN INTERVAL '1 minute' ELSE INTERVAL '0' END),
         resets_at=clock_timestamp()+(CASE WHEN $3 THEN INTERVAL '1 minute' ELSE INTERVAL '0' END)
         WHERE (organization_id,connection_id)=($1,$2)")
         .bind(owner.organization_id().as_uuid()).bind(connection).bind(blocked)
         .execute(&mut *tx).await.unwrap().rows_affected();
    assert_eq!(changed, 1);
    tx.commit().await.unwrap();
}

async fn visible_refresh_credential(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    org: OrganizationId,
    connection: uuid::Uuid,
    version: uuid::Uuid,
) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM linex.plane_credential_versions WHERE (organization_id,connection_id,id)=($1,$2,$3)")
        .bind(org.as_uuid()).bind(connection).bind(version).fetch_one(&mut **tx).await.unwrap()
}

async fn assert_refresh_audit(
    migration: &str,
    org: OrganizationId,
    project: ProjectId,
    task: linex_domain::TaskId,
    actor: UserId,
) {
    let mut connection = migration_connection(migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.audit_events NO FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let bound: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.audit_events
        WHERE (organization_id,project_id,actor_user_id)=($1,$2,$3) AND action='workflow.ticket_refresh'
          AND after_state->>'task_id'=$4 AND after_state->>'command_kind'='continue'")
        .bind(org.as_uuid()).bind(project.as_uuid()).bind(actor.as_uuid()).bind(task.to_string())
        .fetch_one(&mut *tx).await.unwrap();
    assert_eq!(bound, 4);
    tx.rollback().await.unwrap();
}

async fn qualify_http_refresh(
    executable: &std::ffi::OsStr,
    owner: OrganizationOwnerContext,
    task: linex_domain::TaskId,
    trigger: &ExternalId,
    (developer, viewer): (UserId, UserId),
    scenario: &str,
) {
    let executable = executable.to_os_string();
    let trigger = trigger.as_str().to_owned();
    let scenario = scenario.to_owned();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(executable)
            .args([
                "task_read_vertical::plane_refresh::browser_refresh_http_child",
                "--exact",
                "--ignored",
                "--nocapture",
            ])
            .env(
                "LINEX_TEST_TASK_HTTP_ORG",
                owner.organization_id().to_string(),
            )
            .env("LINEX_TEST_TASK_HTTP_ACTOR", developer.to_string())
            .env("LINEX_TEST_TASK_HTTP_VIEWER", viewer.to_string())
            .env("LINEX_TEST_TASK_HTTP_REFRESH_TASK", task.to_string())
            .env("LINEX_TEST_TASK_HTTP_REFRESH_RESOURCE", ITEM)
            .env("LINEX_TEST_TASK_HTTP_REFRESH_TRIGGER", trigger)
            .env("LINEX_TEST_TASK_HTTP_REFRESH_SCENARIO", scenario)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed;"),
        "browser Plane refresh HTTP child failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    println!("M4.6 browser Plane refresh HTTP contract passed");
}

async fn assert_qualified_setup_time(
    store: &PostgresPersistence,
    context: TenantContext,
    project: ProjectId,
    task: linex_domain::TaskId,
) {
    let mut tx = crate::context::begin_active_tenant(&store.pool, context)
        .await
        .unwrap();
    let (proof, setup, proof_number, setup_number): (time::OffsetDateTime, time::OffsetDateTime, i64, i64) = sqlx::query_as(
        "SELECT t.work_item_eligibility_setup_at, setup.observed_at,
             t.work_item_eligibility_setup_number, setup.number FROM linex.tasks t
         JOIN LATERAL (
           SELECT o.observed_at,s.number FROM linex.project_setup_operations s
           JOIN linex.project_setup_observations o
             ON (o.organization_id,o.project_id,o.operation_id)=(s.organization_id,s.project_id,s.id)
           WHERE s.organization_id=t.organization_id AND s.project_id=t.project_id AND s.state='succeeded'
           ORDER BY s.number DESC LIMIT 1
         ) setup ON true WHERE t.organization_id=$1 AND t.project_id=$2 AND t.id=$3",
    )
    .bind(context.organization_id().as_uuid()).bind(project.as_uuid()).bind(task.as_uuid())
    .fetch_one(&mut *tx).await.unwrap();
    assert_eq!(proof, setup);
    assert_eq!(proof_number, setup_number);
    tx.commit().await.unwrap();
}
