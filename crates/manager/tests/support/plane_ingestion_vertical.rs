use super::{Fixture, send};
use axum::http::StatusCode;
use linex_application::{
    BoxFuture, TenantContext,
    connections::{
        CredentialEncryption, DiscoveredProject,
        limiter::RequestPriority,
        service::{ConnectionService, TicketDiscoveryFactory},
    },
    plane_ingestion::PlaneIngestionService,
    ports::providers::{
        Observation, Operation, PageRequest, ProviderFailure, ProviderKind, ProviderPage,
        ProviderResult, RateObservation, ResourceScope, TicketDiscoveryProvider,
        TicketRequestAccess,
    },
    project_setup::{service::ProjectSetupService, webhook::ProjectWebhookService},
};
use linex_manager::{
    auth::{AuthState, OsSecureRandom},
    http::{plane_webhook::PlaneWebhookState, project_setup::ProjectSetupState},
};
use linex_persistence_postgres::PostgresPersistence;
use linex_provider_plane::{PlaneAdapter, PlaneFactory, PlaneSetupWebhookVerifier};
use serde_json::{Value, json};
use std::{
    fmt::Write as _,
    sync::{Arc, atomic::Ordering},
};

#[path = "../../../../tests/contract/providers/webhook_objects.rs"]
mod objects;
pub(super) use objects::{WebhookObjects, metadata};

pub(super) const PROJECT: &str = "d2100000-0000-4000-8000-000000000001";
const REMAPPED_PROJECT: &str = "d2100000-0000-4000-8000-000000000002";
const ITEM: &str = "d2200000-0000-4000-8000-000000000001";
const SECRET: &str = "synthetic-plane-vertical-signing-secret";
pub(super) const API_KEY: &str = "synthetic-plane-ingress-discovery-key";

struct Discovery;
struct Provider(Arc<dyn TicketRequestAccess>);
impl TicketDiscoveryFactory for Discovery {
    fn create(
        &self,
        access: Arc<dyn TicketRequestAccess>,
    ) -> Result<Arc<dyn TicketDiscoveryProvider>, ProviderFailure> {
        Ok(Arc::new(Provider(access)))
    }
}
impl TicketDiscoveryProvider for Provider {
    fn list_projects<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        _: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<DiscoveredProject>>> {
        Box::pin(async move {
            let permit = self
                .0
                .authorize(context, scope, RequestPriority::Routine)
                .await?;
            assert_eq!(permit.credential.expose(), API_KEY.as_bytes());
            self.0
                .observe(permit.reservation, RateObservation::default(), false)
                .await?;
            Ok(Observation {
                value: ProviderPage {
                    items: [PROJECT, REMAPPED_PROJECT]
                        .into_iter()
                        .map(|id| DiscoveredProject {
                            id: id.into(),
                            name: "Synthetic mapped project".into(),
                        })
                        .collect(),
                    next: None,
                },
                metadata: objects::metadata(Operation::TicketProjects, ProviderKind::Ticket),
            })
        })
    }
}

pub(super) fn configure(
    auth: &mut AuthState,
    p: Arc<PostgresPersistence>,
    encryption: Arc<dyn CredentialEncryption>,
    objects: Arc<WebhookObjects>,
) -> PlaneWebhookState {
    let random = Arc::new(OsSecureRandom);
    auth.plane_connections = Some(Arc::new(ConnectionService {
        repository: p.clone(),
        gate: p.clone(),
        encryption: encryption.clone(),
        factory: Arc::new(Discovery),
        policy: PlaneAdapter::default_rate_policy(),
        random: random.clone(),
    }));
    auth.project_setup = Some(ProjectSetupState {
        repository: p.clone(),
        platform_repository: p.clone(),
        webhooks: p.clone(),
        platform_webhooks: p.clone(),
        public_url: "http://localhost".into(),
        ingestion_available: true,
        encryption: encryption.clone(),
        service: Arc::new(ProjectSetupService {
            repository: p.clone(),
            encryption: encryption.clone(),
            factory: Arc::new(PlaneFactory),
            github_factory: None,
            github_rate_policy: linex_provider_github::GitHubAppFactory::default_rate_policy(),
            plane_rate_policy: PlaneAdapter::default_rate_policy(),
            random: random.clone(),
        }),
    });
    PlaneWebhookState {
        rate_limiter: p.clone(),
        service: Arc::new(ProjectWebhookService {
            repository: p.clone(),
            encryption: encryption.clone(),
            verifier: Arc::new(PlaneSetupWebhookVerifier),
        }),
        ingestion: Some(Arc::new(PlaneIngestionService {
            routing: p.clone(),
            repository: p,
            encryption,
            verifier: Arc::new(PlaneSetupWebhookVerifier),
            objects,
            random,
        })),
    }
}

pub(super) struct MappedProject {
    pub path: String,
    pub plane_connection: String,
    pub plane_discovery: String,
    pub callback: String,
}

pub(super) async fn map_project(f: &Fixture, github_connection: &str) -> MappedProject {
    let organization = format!("/api/v1/organizations/{}", f.org);
    let collection = format!("{organization}/connections/plane");
    let connection = send(&f.app, "POST", &collection, &f.owner,
        Some(json!({"display_name":"Ingress discovery","workspace_slug":"ingress-team","api_key":API_KEY})),
        &[("Idempotency-Key", "ingress-vertical-connect")],
    ).await;
    assert_eq!(connection.status, StatusCode::CREATED);
    let connection = connection.body["id"].as_str().unwrap();
    let operations = format!("{collection}/{connection}/operations");
    let discovery = send(
        &f.app,
        "POST",
        &operations,
        &f.owner,
        Some(json!({"kind":"discover","workspace_slug":"ingress-team"})),
        &[
            ("If-Match", "\"rev-1\""),
            ("Idempotency-Key", "ingress-vertical-discover"),
        ],
    )
    .await;
    assert_eq!(discovery.status, StatusCode::ACCEPTED);
    let discovery = discovery.body["id"].as_str().unwrap();
    assert_eq!(
        f.poll(&format!("{operations}/{discovery}"), &f.owner, &[])
            .await["state"],
        "succeeded"
    );

    let collection = format!("{organization}/projects");
    let project = send(
        &f.app,
        "POST",
        &collection,
        &f.owner,
        Some(json!({"display_name":"Plane webhook test project"})),
        &[("Idempotency-Key", "ingress-vertical-project")],
    )
    .await;
    assert_eq!(project.status, StatusCode::CREATED);
    let path = format!("{collection}/{}", project.body["id"].as_str().unwrap());
    let mapped = send(
        &f.app,
        "PATCH",
        &path,
        &f.owner,
        Some(json!({
            "display_name":"Plane webhook test project",
            "mappings":{
                "plane_connection_id":connection,"plane_discovery_id":discovery,
                "plane_workspace":"ingress-team","plane_project_id":PROJECT,
                "github_connection_id":github_connection,"github_repository_id":"9007199254740993"
            }
        })),
        &[("If-Match", "\"rev-1\"")],
    )
    .await;
    assert_eq!(mapped.status, StatusCode::OK);
    let setup = format!("{path}/setup");
    let configured = send(
        &f.app,
        "PUT",
        &format!("{setup}/webhook"),
        &f.owner,
        Some(json!({"secret":SECRET})),
        &[("If-Match", "\"rev-2\"")],
    )
    .await;
    assert_eq!(configured.status, StatusCode::OK);
    let url = url::Url::parse(configured.body["callback_url"].as_str().unwrap()).unwrap();
    MappedProject {
        path,
        plane_connection: connection.to_owned(),
        plane_discovery: discovery.to_owned(),
        callback: url.path().to_owned(),
    }
}

fn sign(body: &str) -> String {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, SECRET.as_bytes());
    let bytes = ring::hmac::sign(&key, body.as_bytes());
    let mut tag = String::with_capacity(64);
    for b in bytes.as_ref() {
        write!(&mut tag, "{b:02x}").unwrap();
    }
    tag
}

pub(super) async fn webhook_request(
    f: &Fixture,
    path: &str,
    event: &str,
    delivery: &str,
    body: Value,
    signature: Option<&str>,
) -> super::Reply {
    let body = body.to_string();
    let tag = signature.map_or_else(|| sign(&body), str::to_owned);
    raw_webhook_request(f, path, event, delivery, body, &tag).await
}

pub(super) async fn reject_reencoded_webhook(
    f: &Fixture,
    path: &str,
    delivery: &str,
    body: &Value,
) {
    let signature = sign(&body.to_string());
    let reencoded = format!("{body}\n");
    let rejected = raw_webhook_request(f, path, "issue", delivery, reencoded, &signature).await;
    assert_eq!(rejected.status, StatusCode::BAD_REQUEST);
}

async fn raw_webhook_request(
    f: &Fixture,
    path: &str,
    event: &str,
    delivery: &str,
    body: String,
    signature: &str,
) -> super::Reply {
    super::send_body(
        &f.app,
        "POST",
        path,
        "",
        axum::body::Body::from(body),
        &[
            ("x-plane-delivery", delivery),
            ("x-plane-event", event),
            ("x-plane-signature", signature),
        ],
    )
    .await
}

pub(super) async fn run(f: &Fixture, github_connection: &str) {
    const DELETE: &str = "d2300000-0000-4000-8000-000000000001";
    const UPDATE: &str = "d2300000-0000-4000-8000-000000000002";
    let mapped = map_project(f, github_connection).await;
    let task = super::task_read_vertical::exercise(
        f,
        &mapped.path,
        &mapped.plane_connection,
        &mapped.plane_discovery,
        PROJECT,
    )
    .await;
    let setup = format!("{}/setup", mapped.path);
    let path = mapped.callback;
    let deleted = json!({"version":"v2","event":"workitem.deleted","entity_id":ITEM,"event_id":DELETE,"delivery_id":DELETE,"data":{}});
    let a = webhook_request(f, &path, "workitem.deleted", DELETE, deleted, None).await;
    assert_eq!(a.status, StatusCode::OK);
    assert!(a.body.is_null());
    let unconfirmed = send(&f.app, "GET", &setup, &f.owner, None, &[]).await;
    assert!(unconfirmed.body["webhook"]["last_authenticated_at"].is_null());

    let update = json!({"event":"issue","action":"updated","data":{"project":PROJECT,"id":ITEM}});
    let invalid = webhook_request(f, &path, "issue", UPDATE, update.clone(), Some("bad")).await;
    let unknown = webhook_request(
        f,
        &format!("/webhooks/plane/{}", "A".repeat(43)),
        "issue",
        UPDATE,
        update.clone(),
        None,
    )
    .await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
    assert_eq!(invalid.body["error"]["code"], unknown.body["error"]["code"]);
    assert_eq!(
        invalid.body["error"]["message"],
        unknown.body["error"]["message"]
    );
    assert_eq!(f.plane_objects.count(), 1);

    f.plane_objects.fail_next.store(true, Ordering::SeqCst);
    assert_eq!(
        webhook_request(f, &path, "issue", UPDATE, update.clone(), None)
            .await
            .status,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let (a, b) = tokio::join!(
        webhook_request(f, &path, "issue", UPDATE, update.clone(), None),
        webhook_request(f, &path, "issue", UPDATE, update.clone(), None),
    );
    assert_eq!((a.status, b.status), (StatusCode::OK, StatusCode::OK));
    let mut conflicting = update.clone();
    conflicting["additive"] = json!(true);
    assert_eq!(
        webhook_request(f, &path, "issue", UPDATE, conflicting, None)
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(f.plane_objects.count(), 2);
    let verified = send(&f.app, "GET", &setup, &f.owner, None, &[]).await;
    assert_eq!(verified.body["webhook"]["ingestion_available"], true);
    assert!(verified.body["webhook"]["last_authenticated_at"].is_string());
    reject_after_remap_and_delete(f, &setup, &path, update, task).await;
}

async fn reject_after_remap_and_delete(
    f: &Fixture,
    setup: &str,
    path: &str,
    old_body: Value,
    task: linex_domain::TaskId,
) {
    const NEXT: &str = "d2300000-0000-4000-8000-000000000003";
    let project = setup.strip_suffix("/setup").unwrap();
    let current = send(&f.app, "GET", project, &f.owner, None, &[]).await;
    assert_eq!(current.status, StatusCode::OK);
    let mut mapping = current.body["mappings"].clone();
    mapping["plane_project_id"] = json!(REMAPPED_PROJECT);
    let updated = send(
        &f.app,
        "PATCH",
        project,
        &f.owner,
        Some(json!({"display_name":"Plane webhook test project","mappings":mapping})),
        &[("If-Match", current.headers["etag"].to_str().unwrap())],
    )
    .await;
    assert_eq!(updated.status, StatusCode::OK);
    let rejected = webhook_request(f, path, "issue", NEXT, old_body, None).await;
    assert_eq!(rejected.status, StatusCode::BAD_REQUEST);
    assert_eq!(f.plane_objects.count(), 2);

    let task_stream = format!("/api/v1/organizations/{}/tasks/{task}/stream", f.org);
    let mut stream = super::task_read_vertical::stream(&f.app, &task_stream, &f.owner, None).await;
    assert!(
        super::task_read_vertical::frame(&mut stream)
            .await
            .contains("event: task_snapshot")
    );
    let removed = send(
        &f.app,
        "DELETE",
        project,
        &f.owner,
        Some(json!({"typed_name":"Plane webhook test project"})),
        &[("If-Match", updated.headers["etag"].to_str().unwrap())],
    )
    .await;
    assert_eq!(removed.status, StatusCode::OK);
    super::task_read_vertical::assert_closed(&mut stream).await;
    let body =
        json!({"event":"issue","action":"updated","data":{"project":REMAPPED_PROJECT,"id":ITEM}});
    let deleted = webhook_request(f, path, "issue", NEXT, body, None).await;
    assert_eq!(deleted.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        deleted.body["error"]["code"],
        rejected.body["error"]["code"]
    );
    assert_eq!(f.plane_objects.count(), 2);
}
