//! Credential-free provider composition over Manager HTTP and PostgreSQL.

use std::sync::Arc;

use linex_application::{
    AuthenticatedUserContext, BoxFuture, ConfigureProjectSettings, IdempotencyInput, TenantContext,
    authorize_project,
    connections::limiter::RequestPriority,
    plane_ingestion::{
        PlaneDeliveryProcessor, PlaneEligibilityService, PlaneWorkKind, PlaneWorkRepository,
        TicketReadFactory,
    },
    ports::providers::{
        CommentRequest, CommitId, EffectReceipt, FailureKind, ObservationIdentity, Operation,
        PageRequest, ProviderFailure, ProviderPage, ProviderResult, Resource, ResourceScope,
        TicketLabel, TicketLabelName, TicketProvider, TicketRequestAccess, TicketState,
        TicketStateGroup, WorkItem, WorkItemState,
    },
    project_setup::{
        git::GitSetupResult,
        plane::PlaneSetupResult,
        required_labels,
        service::{
            ProjectSetupRepository, SetupAuthority, SetupExecutionRepository, SetupLease,
            StartProjectSetup,
        },
        validate_plane_setup,
        webhook::CallbackLocator,
    },
    workflow::{
        ExecutionSeed, SnapshotItem, SnapshotItemKind,
        jobs::{ClaimedTaskJob, JobCompletion, JobLease, TaskJobKind, TaskJobRepository},
        queries::TicketListMetadata,
        transitions::CurrentTaskTicket,
    },
};
use linex_domain::{
    CorrelationId, DomainEventId, ExecutionId, ProjectId, ProviderConnectionId, ProviderEffectId,
    Revision, SettingsRevisionId, TaskId,
    workflow::{AttemptType, WorkflowOrigin},
};
use linex_manager::{config::ManagerConfig, encryption::Keyring};
use linex_persistence_postgres::{
    ConnectionSecurity, PostgresPersistence, RuntimeDatabaseOptions, RuntimePoolConfig,
};
use serde_json::Value;
use sha2::{Digest as _, Sha256};
use sqlx::{Connection as _, PgConnection};

use super::plane_ingestion_vertical::{
    API_KEY, MappedProject, PROJECT, map_project, reject_reencoded_webhook, webhook_request,
};
use super::task_read_vertical::{event_data, event_id, frame, stream};
use super::{Configuration, Fixture, StatusCode, json, send};

#[path = "../../../../tests/contract/providers/mod.rs"]
mod contracts;
use contracts::{
    FixtureControl, FixtureData, external,
    fake::{BehavioralProvider, FakeFactory},
};
type ProviderFixture = contracts::Fixture<BehavioralProvider, contracts::fake::Control>;

#[path = "walking_execution.rs"]
mod execution;
#[path = "walking_merge.rs"]
mod merge;
#[path = "walking_publication.rs"]
mod publication;
use execution::{Checkout, cleanup, provision, run_agent_stages};

const OPEN: &str = "d2200000-0000-4000-8000-000000000011";
const CLOSED: &str = "d2200000-0000-4000-8000-000000000012";
const STARTED: &str = "walking-in-progress";
const DONE: &str = "walking-done";
const VALIDATION_SCRIPT: &str = r#"[[ $(<fixture.txt) == "$EXPECTED_FIXTURE" ]]"#;

struct ReadFactory(BehavioralProvider);
struct ScopedRead {
    ticket: BehavioralProvider,
    access: Arc<dyn TicketRequestAccess>,
}

impl TicketReadFactory for ReadFactory {
    fn create(
        &self,
        access: Arc<dyn TicketRequestAccess>,
    ) -> Result<Arc<dyn TicketProvider>, ProviderFailure> {
        Ok(Arc::new(ScopedRead {
            ticket: self.0.clone(),
            access,
        }))
    }
}

impl TicketProvider for ScopedRead {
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
            let credential_matches = permit.credential.expose() == API_KEY.as_bytes();
            assert!(
                credential_matches,
                "the fixture requires the scoped synthetic credential"
            );
            self.access.recheck(context, &resource.scope).await?;
            let result = self.ticket.read_work_item(context, resource).await;
            let metadata = match &result {
                Ok(read) => &read.metadata,
                Err(error) => &*error.metadata,
            };
            let throttled = result
                .as_ref()
                .is_err_and(|error| error.kind == FailureKind::Throttled);
            self.access
                .observe(permit.reservation, metadata.rate.clone(), throttled)
                .await?;
            result
        })
    }

    fn list_work_items<'a>(
        &'a self,
        _: TenantContext,
        _: &'a ResourceScope,
        _: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<WorkItem>>> {
        panic!("the eligibility consumer must read one exact work item")
    }

    fn post_comment(
        &self,
        _: TenantContext,
        _: CommentRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        panic!("the eligibility consumer has read-only authority")
    }

    fn observe_comment<'a>(
        &'a self,
        _: TenantContext,
        _: &'a Resource,
        _: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        panic!("the eligibility consumer reads work items")
    }
}

pub(super) async fn run(f: &Fixture, github_connection: &str) {
    let mapped = map_project(f, github_connection).await;
    let project = mapped
        .path
        .rsplit('/')
        .next()
        .unwrap()
        .parse::<ProjectId>()
        .unwrap();
    let checkout = Checkout::new();
    let provider = provider_fixture(f, &mapped, github_connection, checkout.head());

    let project_revision = qualify_setup(f, &mapped, project, &provider.data).await;
    enable_fixture_project(project, "draft").await;
    let collection = format!("/api/v1/organizations/{}/tasks?project_id={project}", f.org);
    let before = send(&f.peer, "GET", &collection, &f.owner, None, &[]).await;
    assert_eq!(before.status, StatusCode::OK);
    assert_eq!(before.body["items"], json!([]));

    deliver(f, &mapped).await;
    assert_eq!(provider.control.calls(Operation::TicketRead), 0);
    assert_eq!(
        send(&f.peer, "GET", &collection, &f.owner, None, &[])
            .await
            .body["items"],
        json!([])
    );
    stop_before_eligibility(project).await;
    let processor = processor(f, provider.port.clone());
    processor.poll_once().await.unwrap();
    processor.poll_once().await.unwrap();
    assert_eq!(provider.control.calls(Operation::TicketRead), 4);
    eprintln!("Walking skeleton processed the signed Plane delivery.");

    let page = send(&f.peer, "GET", &collection, &f.owner, None, &[]).await;
    assert_eq!(page.status, StatusCode::OK);
    let [task] = page.body["items"].as_array().unwrap().as_slice() else {
        panic!("one qualified task expected")
    };
    assert_eq!(task["work_item_id"], OPEN);
    assert_eq!(task["title"], "scope-0-a");
    assert_eq!(task["lifecycle_state"], "queued");
    assert_eq!(task["revision"], 1);
    let task_url = format!(
        "/api/v1/organizations/{}/tasks/{}",
        f.org,
        task["id"].as_str().unwrap()
    );
    let history = send(
        &f.peer,
        "GET",
        &format!("{task_url}/events"),
        &f.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(history.status, StatusCode::OK);
    let [event] = history.body["items"].as_array().unwrap().as_slice() else {
        panic!("one committed creation event expected")
    };
    assert_eq!(event["revision"], 1);
    assert_eq!(event["origin"], "plane");
    assert_eq!(event["reason_code"], "task_created");
    assert_delivery_history(project).await;
    let viewer_role = add_viewer(f, project).await;
    let stream_path = format!("{task_url}/stream");
    let mut initial = stream(&f.app, &stream_path, &f.other, None).await;
    let snapshot = frame(&mut initial).await;
    assert!(snapshot.contains("event: task_snapshot"));
    assert_eq!(event_data(&snapshot)["revision"], 1);
    drop(initial);
    prepare_attempt(f, &provider, &task_url, project_revision).await;
    let task_id = task["id"].as_str().unwrap().parse::<TaskId>().unwrap();
    provision(f, &provider, project, task_id, &checkout).await;
    run_agent_stages(&provider, task_id, &checkout).await;
    eprintln!("Walking skeleton completed the provision and agent jobs.");
    publication::verify(f, &provider, task_id, &task_url, &mapped, &checkout).await;
    cleanup(&provider, task_id).await;
    merge::qualify(f, &provider, task_id, &task_url, &mapped, viewer_role).await;
    assert_viewer_replay(f, &task_url, &stream_path, event_id(&snapshot)).await;
}

async fn stop_before_eligibility(project: ProjectId) {
    let stopped = runtime_replica();
    let routes = stopped.due_work().await.unwrap();
    assert_eq!(routes.len(), 4);
    let route = routes[0];
    assert_eq!(route.project, project);
    assert_eq!(route.kind, PlaneWorkKind::Eligibility);
    let lease = stopped
        .claim_work(route.manager_context(), route)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(lease.fence, 1);
    drop(stopped);

    let mut connection = migration_connection().await;
    let mut tx = connection.begin().await.unwrap();
    sqlx::raw_sql("ALTER TABLE linex.plane_ingestion_queue DISABLE ROW LEVEL SECURITY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let expired = sqlx::query(
        "UPDATE linex.plane_ingestion_queue SET available_at=transaction_timestamp()-interval '1 second',
           lease_until=transaction_timestamp()-interval '1 second'
         WHERE organization_id=$1 AND project_id=$2 AND delivery_id=$3 AND kind='eligibility' AND fence=$4",
    ).bind(route.organization.as_uuid()).bind(project.as_uuid()).bind(route.delivery.as_uuid()).bind(lease.fence)
    .execute(&mut *tx).await.unwrap().rows_affected();
    assert_eq!(expired, 1);
    sqlx::raw_sql("ALTER TABLE linex.plane_ingestion_queue ENABLE ROW LEVEL SECURITY")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

fn provider_fixture(
    f: &Fixture,
    mapped: &MappedProject,
    github_connection: &str,
    base: CommitId,
) -> ProviderFixture {
    let mut data = FixtureData::synthetic();
    data.expected_head = base;
    data.scopes[0] = ResourceScope {
        organization_id: f.org,
        connection_id: mapped.plane_connection.parse().unwrap(),
        namespace: external(&format!("ingress-team/{PROJECT}")),
    };
    data.scopes[1] = ResourceScope {
        organization_id: f.org,
        connection_id: ProviderConnectionId::generate(),
        namespace: external("walking-agent"),
    };
    data.scopes[2] = ResourceScope {
        organization_id: f.org,
        connection_id: github_connection.parse().unwrap(),
        namespace: external("123"),
    };
    data.resource_ids[0] = external(OPEN);
    data.resource_ids[1] = external(CLOSED);
    data.resource_ids[2] = external("9007199254740993");
    data.deduplication = linex_application::ports::providers::EffectDeduplication::NotGuaranteed;
    let provider = FakeFactory::with_data(data);
    let closed = provider.data.resource(0, "b");
    let item = WorkItem {
        resource: closed.clone(),
        title: contracts::text("Closed work item"),
        description: Some(contracts::text("Synthetic description")),
        list_metadata: TicketListMetadata::default(),
        labels: vec![provider.data.ticket_label.clone()],
        assignees: vec![],
        state: WorkItemState::Completed,
        observation: ObservationIdentity {
            delivery_id: None,
            resource_version: None,
            provider_updated_at: None,
        },
    };
    provider
        .control
        .ticket_observations(&closed, vec![item.clone(), item]);
    provider
}

struct ViewerRole {
    path: String,
    etag: String,
}

async fn add_viewer(f: &Fixture, project: ProjectId) -> ViewerRole {
    let members = format!("/api/v1/organizations/{}/members", f.org);
    let member = send(
        &f.app,
        "POST",
        &members,
        &f.owner,
        Some(json!({"email":"git-api-other@example.invalid", "role":"member"})),
        &[("Idempotency-Key", "walking-skeleton-member")],
    )
    .await;
    assert_eq!(member.status, StatusCode::CREATED);
    let roles = format!("/api/v1/projects/{project}/roles");
    let role = send(
        &f.app,
        "POST",
        &roles,
        &f.owner,
        Some(json!({"organization_membership_id": member.body["id"], "role":"viewer"})),
        &[("Idempotency-Key", "walking-skeleton-viewer")],
    )
    .await;
    assert_eq!(role.status, StatusCode::CREATED);
    ViewerRole {
        path: format!("{roles}/{}", role.body["id"].as_str().unwrap()),
        etag: role.headers["etag"].to_str().unwrap().to_owned(),
    }
}

async fn assert_viewer_replay(f: &Fixture, task_url: &str, stream_path: &str, position: &str) {
    let detail = send(
        &f.peer,
        "GET",
        &format!("{task_url}/details"),
        &f.other,
        None,
        &[],
    )
    .await;
    assert_eq!(detail.status, StatusCode::FORBIDDEN);
    let history = send(
        &f.peer,
        "GET",
        &format!("{task_url}/events"),
        &f.other,
        None,
        &[],
    )
    .await;
    assert_eq!(history.status, StatusCode::OK);
    let [
        created,
        requested,
        provisioning,
        assessing,
        implementing,
        validating,
        review,
        merge_queued,
        denied,
        accepted_again,
        merging,
        head_changed,
        refreshed,
        refreshed_merge,
        completed,
    ] = history.body["items"].as_array().unwrap().as_slice()
    else {
        panic!("expected the committed task, execution and merge histories");
    };
    assert_eq!(created["revision"], 1);
    assert_eq!(requested["reason_code"], "start_requested");
    assert_eq!(provisioning["lifecycle_state"], "provisioning");
    assert_eq!(assessing["lifecycle_state"], "assessing");
    assert_eq!(implementing["lifecycle_state"], "implementing");
    assert_eq!(validating["lifecycle_state"], "validating");
    assert_eq!(review["lifecycle_state"], "awaiting_review");
    assert_eq!(merge_queued["lifecycle_state"], "merge_queued");
    assert_eq!(denied["reason_code"], "forbidden");
    assert_eq!(accepted_again["lifecycle_state"], "merge_queued");
    assert_eq!(merging["lifecycle_state"], "merging");
    assert_eq!(head_changed["reason_code"], "merge_head_changed");
    assert_eq!(refreshed["lifecycle_state"], "merge_queued");
    assert_eq!(refreshed_merge["lifecycle_state"], "merging");
    assert_eq!(completed["lifecycle_state"], "completed");
    let mut replay = stream(&f.peer, stream_path, &f.other, Some(position)).await;
    let mut last = position.to_owned();
    for (revision, expected) in [
        (2, requested),
        (3, provisioning),
        (4, assessing),
        (5, implementing),
        (6, validating),
        (7, review),
        (8, merge_queued),
        (9, denied),
        (10, accepted_again),
        (11, merging),
        (12, head_changed),
        (13, refreshed),
        (14, refreshed_merge),
        (15, completed),
    ] {
        let update = frame(&mut replay).await;
        assert!(update.contains("event: task_event"));
        let data = event_data(&update);
        assert_eq!(&data, expected);
        assert_eq!(data["revision"], revision);
        assert_ne!(event_id(&update), last);
        event_id(&update).clone_into(&mut last);
        assert!(data.get("command_id").is_none());
        assert!(data.get("actor_user_id").is_none());
    }
    let snapshot = frame(&mut replay).await;
    assert!(snapshot.contains("event: task_snapshot"));
    let detail = send(&f.peer, "GET", task_url, &f.other, None, &[]).await;
    assert_eq!(detail.status, StatusCode::OK);
    assert_eq!(event_data(&snapshot), detail.body);
}

async fn claim_job(
    repository: &PostgresPersistence,
    kind: TaskJobKind,
    task: TaskId,
) -> ClaimedTaskJob {
    let routes = repository.due_jobs(kind).await.unwrap();
    let [route] = routes.as_slice() else {
        panic!("one due {kind:?} job expected")
    };
    let job = repository
        .claim_job(route.manager_context(), *route, DomainEventId::generate())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(job.task.task, task);
    job
}

async fn restart_before_job(
    kind: TaskJobKind,
    task: TaskId,
) -> (Arc<PostgresPersistence>, ClaimedTaskJob) {
    let stopped = runtime_replica();
    let original = claim_job(&stopped, kind, task).await;
    drop(stopped);
    expire_job(original.lease).await;
    let restarted = runtime_replica();
    let job = claim_job(&restarted, kind, task).await;
    assert_eq!(job.lease.route, original.lease.route);
    assert_eq!(job.lease.fence, original.lease.fence + 1);
    assert_eq!(job.issuing_revision, original.issuing_revision);
    assert_eq!(job.execution, original.execution);
    (restarted, job)
}
async fn qualify_setup(
    f: &Fixture,
    mapped: &MappedProject,
    project: ProjectId,
    data: &FixtureData,
) -> Revision {
    let settings_url = format!("{}/settings", mapped.path);
    let settings = send(&f.app, "GET", &settings_url, &f.owner, None, &[]).await;
    assert_eq!(settings.status, StatusCode::OK);
    let mut requested = settings.body["initial"].clone();
    requested["in_progress_state"] = json!(STARTED);
    requested["done_state"] = json!(DONE);
    requested["validation"]["body"] = json!(VALIDATION_SCRIPT);
    let saved = send(
        &f.app,
        "PATCH",
        &settings_url,
        &f.owner,
        Some(json!({"expected_settings_number": Value::Null, "requested": requested})),
        &[("If-Match", settings.headers["etag"].to_str().unwrap())],
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK);
    let expected = Revision::new(saved.body["revision"].as_i64().unwrap()).unwrap();
    qualify_setup_revision(f, project, data, expected, 0x32).await;
    expected
}

async fn qualify_setup_revision(
    f: &Fixture,
    project: ProjectId,
    data: &FixtureData,
    expected: Revision,
    idempotency_slot: u8,
) {
    let actor = AuthenticatedUserContext::from_authenticated_session(
        f.owner_user,
        CorrelationId::generate(),
    );
    let grant = authorize_project::<ConfigureProjectSettings>(f.p.as_ref(), actor, project)
        .await
        .unwrap();
    let operation =
        f.p.start(
            grant,
            StartProjectSetup {
                expected,
                idempotency: IdempotencyInput {
                    key_hash: [idempotency_slot; 32],
                    request_fingerprint: [0x33; 32],
                },
                initial_locator: CallbackLocator::new([0x34; 32]),
            },
        )
        .await
        .unwrap();
    let authority = SetupAuthority::Project(grant);
    let lease =
        f.p.claim(authority.clone(), operation.id)
            .await
            .unwrap()
            .unwrap();
    let plane = setup_catalog(data, &lease);
    f.p.complete_plane(
        authority,
        lease,
        Ok(plane),
        Some(Ok(GitSetupResult {
            reference: data.git_default_ref.clone(),
            commit: data.expected_head.clone(),
            archived: false,
            disabled: false,
            missing_permissions: vec![],
            ruleset_signatures_required: false,
        })),
        None,
    )
    .await
    .unwrap();
}

fn setup_catalog(data: &FixtureData, lease: &SetupLease) -> PlaneSetupResult {
    assert_eq!(lease.binding.plane_scope, data.scopes[0]);
    let resource = |id| Resource {
        scope: data.scopes[0].clone(),
        id,
    };
    let labels: Vec<_> = required_labels(&lease.trigger_label)
        .unwrap()
        .into_iter()
        .enumerate()
        .map(|(index, name)| TicketLabel {
            resource: resource(if index == 0 {
                data.ticket_label.clone()
            } else {
                external(name.as_str())
            }),
            name,
        })
        .collect();
    let states: Vec<_> = [
        (STARTED, TicketStateGroup::Started),
        (DONE, TicketStateGroup::Completed),
    ]
    .into_iter()
    .map(|(name, group)| TicketState {
        resource: resource(external(name)),
        name: TicketLabelName::new(name).unwrap(),
        group,
    })
    .collect();
    let validation = validate_plane_setup(
        &data.scopes[0],
        &lease.trigger_label,
        Some(STARTED),
        Some(DONE),
        &labels,
        &states,
    )
    .unwrap();
    assert!(validation.ready());
    PlaneSetupResult {
        validation,
        labels,
        states,
        manual_labels: vec![],
        uncertain_labels: vec![],
    }
}

async fn deliver(f: &Fixture, mapped: &MappedProject) {
    for (index, (item, sequence, action)) in [
        (OPEN, 2, "updated"),
        (OPEN, 1, "created"),
        (OPEN, 2, "updated"),
        (CLOSED, 4, "updated"),
        (CLOSED, 3, "created"),
    ]
    .into_iter()
    .enumerate()
    {
        let body = json!({"event":"issue","action":action,"data":{"project":PROJECT,"id":item,"title":"Stale webhook claim","description":"Stale description","state":"open","labels":["trigger"]}});
        let id = format!("d2300000-0000-4000-8000-0000000000{sequence:02}");
        if index == 0 {
            reject_reencoded_webhook(f, &mapped.callback, &id, &body).await;
        }
        let response = webhook_request(f, &mapped.callback, "issue", &id, body, None).await;
        assert_eq!(response.status, StatusCode::OK);
        assert!(response.body.is_null());
    }
    assert_eq!(f.plane_objects.count(), 4);
}

fn processor(f: &Fixture, ticket: BehavioralProvider) -> PlaneDeliveryProcessor {
    let repository = runtime_replica();
    let config = ManagerConfig::load(&Configuration, &Configuration).unwrap();
    PlaneDeliveryProcessor {
        queue: repository.clone(),
        eligibility: Arc::new(PlaneEligibilityService {
            repository,
            encryption: Arc::new(
                Keyring::from_config(config.config.encryption.as_ref().unwrap()).unwrap(),
            ),
            factory: Arc::new(ReadFactory(ticket)),
            rate_policy: linex_provider_plane::PlaneAdapter::default_rate_policy(),
        }),
        objects: f.plane_objects.clone(),
    }
}

fn runtime_replica() -> Arc<PostgresPersistence> {
    let url = std::env::var("LINEX_TEST_DATABASE_RUNTIME_URL").expect("isolated runtime URL");
    Arc::new(
        PostgresPersistence::connect_lazy(
            RuntimeDatabaseOptions::parse(&url, ConnectionSecurity::Production).unwrap(),
            RuntimePoolConfig::new(4).unwrap(),
        )
        .unwrap(),
    )
}

async fn prepare_attempt(
    f: &Fixture,
    provider: &ProviderFixture,
    task_url: &str,
    project_revision: Revision,
) {
    let details_url = format!("{task_url}/details");
    let before = send(&f.peer, "GET", &details_url, &f.owner, None, &[]).await;
    assert_eq!(before.status, StatusCode::OK);
    let task = before.body["task"]["id"]
        .as_str()
        .unwrap()
        .parse::<TaskId>()
        .unwrap();
    let requested = send(
        &f.app,
        "POST",
        &format!("{task_url}/commands/start"),
        &f.owner,
        Some(json!({"expected_state": "queued"})),
        &[
            ("If-Match", before.headers["etag"].to_str().unwrap()),
            ("Idempotency-Key", "walking-skeleton-start"),
        ],
    )
    .await;
    assert_eq!(
        requested.status,
        StatusCode::ACCEPTED,
        "{:?}",
        requested.body
    );
    let operation = requested.body["operation_url"].as_str().unwrap();
    assert_eq!(
        send(&f.peer, "GET", operation, &f.owner, None, &[])
            .await
            .body["state"],
        "accepted"
    );

    let job = compete_for_preparation().await;
    let route = job.lease.route;
    let context = route.manager_context();
    assert_eq!(job.task.task, task);
    assert_eq!(job.lease.fence, 1);
    assert_eq!(provider.control.calls(Operation::TicketRead), 4);
    expire_job(job.lease).await;

    let restarted = runtime_replica();
    assert_eq!(
        restarted
            .due_jobs(TaskJobKind::PrepareAttempt)
            .await
            .unwrap(),
        [route]
    );
    let takeover = restarted
        .claim_job(context, route, DomainEventId::generate())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(takeover.lease.fence, job.lease.fence + 1);
    assert_eq!(takeover.issuing_revision, job.issuing_revision);
    let item = provider
        .port
        .read_work_item(context, &provider.data.resource(0, "a"))
        .await
        .unwrap()
        .value;
    assert_eq!(provider.control.calls(Operation::TicketRead), 5);
    let ticket = || CurrentTaskTicket {
        item: &item,
        trigger_label: &provider.data.ticket_label,
        automation_identity: None,
        project_revision,
        task_revision: takeover.issuing_revision,
    };
    let pin = before.body["settings_revision_id"].as_str().unwrap();
    let seed = execution_seed(takeover, pin.parse().unwrap(), &item);
    assert_eq!(
        f.p.complete_preparation(context, job.lease, seed.clone(), ticket())
            .await
            .unwrap(),
        JobCompletion::LeaseLost
    );
    let execution = seed.id;
    assert_eq!(
        restarted
            .complete_preparation(context, takeover.lease, seed, ticket())
            .await
            .unwrap(),
        JobCompletion::Applied(Revision::new(takeover.issuing_revision.get() + 1).unwrap())
    );
    let after = send(&f.peer, "GET", &details_url, &f.owner, None, &[]).await;
    assert_eq!(after.body["task"]["lifecycle_state"], "provisioning");
    assert_eq!(after.body["executions"].as_array().unwrap().len(), 1);
    assert_eq!(after.body["executions"][0]["id"], execution.to_string());
    assert_eq!(after.body["executions"][0]["settings_revision_id"], pin);
    assert_eq!(
        send(&f.peer, "GET", operation, &f.owner, None, &[])
            .await
            .body["state"],
        "applied"
    );
}

async fn compete_for_preparation() -> ClaimedTaskJob {
    let first = runtime_replica();
    let second = runtime_replica();
    let jobs = first.due_jobs(TaskJobKind::PrepareAttempt).await.unwrap();
    let [route] = jobs.as_slice() else {
        panic!("one durable preparation job expected")
    };
    let context = route.manager_context();
    let (left, right) = tokio::join!(
        first.claim_job(context, *route, DomainEventId::generate()),
        second.claim_job(context, *route, DomainEventId::generate()),
    );
    let ((Some(job), None) | (None, Some(job))) = (left.unwrap(), right.unwrap()) else {
        panic!("exactly one replica must win the preparation claim");
    };
    job
}

fn execution_seed(
    job: ClaimedTaskJob,
    settings_revision: SettingsRevisionId,
    item: &WorkItem,
) -> ExecutionSeed {
    ExecutionSeed {
        id: ExecutionId::generate(),
        task_id: job.task.task,
        expected_task_revision: job.issuing_revision,
        attempt_type: AttemptType::Readiness,
        command_id: None,
        origin: WorkflowOrigin::Plane,
        snapshot_id: DomainEventId::generate(),
        settings_revision,
        settings_number: Revision::new(1).unwrap(),
        retention_days: 30,
        items: [
            (SnapshotItemKind::PlaneTitle, item.title.as_str()),
            (
                SnapshotItemKind::PlaneDescription,
                item.description.as_ref().unwrap().as_str(),
            ),
        ]
        .into_iter()
        .map(|(kind, content)| SnapshotItem {
            kind,
            source_identity: format!("{OPEN}/{}", kind.as_str()),
            source_version: item
                .observation
                .resource_version
                .as_ref()
                .map(|version| version.as_str().to_owned()),
            content_sha256: Sha256::digest(content.as_bytes()).into(),
            content: content.to_owned(),
        })
        .collect(),
        requested_cli: "synthetic-pinned-cli".into(),
        requested_model: None,
        requested_reasoning: None,
    }
}

async fn expire_job(lease: JobLease) {
    let mut connection = migration_connection().await;
    let mut tx = connection.begin().await.unwrap();
    sqlx::raw_sql("ALTER TABLE linex.task_jobs DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_job_dispatch DISABLE ROW LEVEL SECURITY").execute(&mut *tx).await.unwrap();
    let expiry: time::OffsetDateTime = sqlx::query_scalar(
        "UPDATE linex.task_jobs SET lease_started_at=statement_timestamp()-interval '31 seconds',
         lease_until=statement_timestamp()-interval '1 second' WHERE organization_id=$1 AND id=$2
           AND lease_owner=$3 AND fence=$4 RETURNING lease_until",
    )
    .bind(lease.route.organization.as_uuid())
    .bind(lease.route.id.as_uuid())
    .bind(lease.owner.as_uuid())
    .bind(lease.fence)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(
        sqlx::query(
            "UPDATE linex.task_job_dispatch SET due_at=$3 WHERE organization_id=$1 AND job_id=$2"
        )
        .bind(lease.route.organization.as_uuid())
        .bind(lease.route.id.as_uuid())
        .bind(expiry)
        .execute(&mut *tx)
        .await
        .unwrap()
        .rows_affected(),
        1
    );
    sqlx::raw_sql("ALTER TABLE linex.task_jobs ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.task_job_dispatch ENABLE ROW LEVEL SECURITY").execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
}

async fn migration_connection() -> PgConnection {
    let url = std::env::var("LINEX_TEST_DATABASE_MIGRATION_URL").expect("isolated migration URL");
    PgConnection::connect(&url)
        .await
        .expect("disposable migration connection")
}

async fn enable_fixture_project(project: ProjectId, previous: &str) {
    // Establish only the readiness prerequisite owned by the later credential,
    // machine and secret packages. This only changes project readiness.
    let mut connection = migration_connection().await;
    let mut tx = connection.begin().await.unwrap();
    sqlx::raw_sql("ALTER TABLE linex.projects DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.project_provider_mappings DISABLE ROW LEVEL SECURITY").execute(&mut *tx).await.unwrap();
    for sql in [
        "UPDATE linex.projects SET lifecycle_state='enabled' WHERE id=$1 AND lifecycle_state=$2",
        "UPDATE linex.project_provider_mappings SET lifecycle_state='enabled' WHERE project_id=$1 AND lifecycle_state=$2",
    ] {
        assert_eq!(
            sqlx::query(sql)
                .bind(project.as_uuid())
                .bind(previous)
                .execute(&mut *tx)
                .await
                .unwrap()
                .rows_affected(),
            1
        );
    }
    sqlx::raw_sql("SET CONSTRAINTS ALL IMMEDIATE; ALTER TABLE linex.projects ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.project_provider_mappings ENABLE ROW LEVEL SECURITY").execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
}

async fn assert_delivery_history(project: ProjectId) {
    let mut connection = migration_connection().await;
    let mut tx = connection.begin().await.unwrap();
    sqlx::raw_sql("ALTER TABLE linex.plane_ingested_deliveries DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.audit_events DISABLE ROW LEVEL SECURITY").execute(&mut *tx).await.unwrap();
    let (deliveries, creations): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM linex.plane_ingested_deliveries WHERE project_id=$1 AND accepted_at IS NOT NULL AND processing_status = 'decided'),
                (SELECT count(*) FROM linex.audit_events WHERE project_id=$1 AND action='workflow.task_create')",
    ).bind(project.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    let normalized: Vec<(String, String)> = sqlx::query_as(
        "SELECT work_item_id,event_kind FROM linex.plane_ingested_deliveries WHERE project_id=$1 ORDER BY work_item_id,event_kind",
    ).bind(project.as_uuid()).fetch_all(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();
    assert_eq!((deliveries, creations), (4, 1));
    assert_eq!(
        normalized,
        [
            (OPEN.to_owned(), "item_created".to_owned()),
            (OPEN.to_owned(), "item_updated".to_owned()),
            (CLOSED.to_owned(), "item_created".to_owned()),
            (CLOSED.to_owned(), "item_updated".to_owned()),
        ]
    );
}
