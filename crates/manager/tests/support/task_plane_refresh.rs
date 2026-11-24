use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

use axum::{Router, http::StatusCode};
use linex_application::{
    BoxFuture, ProtocolSecret, TenantContext,
    connections::{
        CredentialBinding, CredentialEncryption, CredentialType, EncryptedCredential,
        EncryptionFailure, limiter::RequestPriority,
    },
    plane_ingestion::TicketReadFactory,
    ports::providers::{
        CommentRequest, EffectReceipt, ExternalId, Observation, ObservationIdentity, Operation,
        PageRequest, ProviderFailure, ProviderKind, ProviderPage, ProviderResult, RateObservation,
        Resource, ResourceScope, TicketProvider, TicketRequestAccess, UntrustedText, WorkItem,
        WorkItemState,
    },
    workflow::{plane_refresh::BrowserPlaneRefreshService, queries::TicketListMetadata},
};
use linex_domain::{ProviderEffectId, UserId};
use serde_json::json;
use tokio::sync::Notify;

use super::{fixture_input, send, task_http_clients_with_refresh};

struct Oracle {
    item: ExternalId,
    trigger: ExternalId,
    open: bool,
    reads: AtomicUsize,
    substitute: AtomicBool,
    hold: AtomicBool,
    entered: Notify,
    released: Notify,
}

struct Factory(Arc<Oracle>);

impl TicketReadFactory for Factory {
    fn create(
        &self,
        access: Arc<dyn TicketRequestAccess>,
    ) -> Result<Arc<dyn TicketProvider>, ProviderFailure> {
        Ok(Arc::new(Provider {
            oracle: self.0.clone(),
            access,
        }))
    }
}

struct Provider {
    oracle: Arc<Oracle>,
    access: Arc<dyn TicketRequestAccess>,
}

impl TicketProvider for Provider {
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
            assert_eq!(
                permit.credential.expose(),
                b"synthetic-browser-refresh-token"
            );
            self.access.recheck(context, &resource.scope).await?;
            assert_eq!(resource.id, self.oracle.item);
            assert_eq!(resource.scope.organization_id, context.organization_id());
            self.oracle.reads.fetch_add(1, Ordering::SeqCst);
            self.access
                .observe(permit.reservation, RateObservation::default(), false)
                .await?;
            self.access.recheck(context, &resource.scope).await?;
            if self.oracle.hold.swap(false, Ordering::SeqCst) {
                self.oracle.entered.notify_one();
                self.oracle.released.notified().await;
            }

            let mut resource = resource.clone();
            if self.oracle.substitute.load(Ordering::SeqCst) {
                resource.id = ExternalId::new("synthetic-substituted-item").unwrap();
            }
            Ok(Observation {
                value: WorkItem {
                    resource,
                    title: UntrustedText::new("Synthetic refreshed task").unwrap(),
                    description: Some(
                        UntrustedText::new("Synthetic private task description").unwrap(),
                    ),
                    labels: vec![self.oracle.trigger.clone()],
                    assignees: vec![],
                    state: if self.oracle.open {
                        WorkItemState::Open
                    } else {
                        WorkItemState::Canceled
                    },
                    observation: ObservationIdentity {
                        delivery_id: None,
                        resource_version: None,
                        provider_updated_at: None,
                    },
                    list_metadata: TicketListMetadata::default(),
                },
                metadata: super::super::plane_ingestion_vertical::metadata(
                    Operation::TicketRead,
                    ProviderKind::Ticket,
                ),
            })
        })
    }

    fn list_work_items<'a>(
        &'a self,
        _: TenantContext,
        _: &'a ResourceScope,
        _: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<WorkItem>>> {
        panic!("browser refresh must read only the scoped work item")
    }

    fn post_comment(
        &self,
        _: TenantContext,
        _: CommentRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        panic!("browser refresh must not mutate Plane")
    }

    fn observe_comment<'a>(
        &'a self,
        _: TenantContext,
        _: &'a Resource,
        _: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        panic!("browser refresh has no Plane comment scope")
    }
}

struct FixtureEncryption;

impl CredentialEncryption for FixtureEncryption {
    fn encrypt(
        &self,
        _: CredentialBinding,
        _: &ProtocolSecret,
    ) -> Result<EncryptedCredential, EncryptionFailure> {
        Err(EncryptionFailure)
    }

    fn decrypt(
        &self,
        binding: CredentialBinding,
        envelope: &EncryptedCredential,
    ) -> Result<ProtocolSecret, EncryptionFailure> {
        assert_eq!(binding.credential_type, CredentialType::TicketApiKey);
        assert_eq!(envelope.key_version, "test-key-v1");
        Ok(ProtocolSecret::new(
            b"synthetic-browser-refresh-token".to_vec(),
        ))
    }

    fn key_versions(&self) -> Vec<String> {
        vec!["test-key-v1".into()]
    }
}

async fn start(
    app: &Router,
    route: &str,
    cookie: &str,
    key: &str,
    etag: &str,
) -> super::super::Reply {
    let key = format!("browser-{key}");
    send(
        app,
        "POST",
        route,
        cookie,
        Some(json!({"expected_state":"queued"})),
        &[("If-Match", etag), ("Idempotency-Key", &key)],
    )
    .await
}

#[tokio::test]
#[ignore = "runs against a current qualified setup in the PostgreSQL integration harness"]
async fn browser_refresh_http_child() {
    let scenario = fixture_input("LINEX_TEST_TASK_HTTP_REFRESH_SCENARIO");
    let session = match scenario.as_str() {
        "limited" => 0x73,
        "ineligible" => 0x74,
        "accepted" => 0x70,
        _ => panic!("unrecognized browser refresh test scenario"),
    };
    let oracle = Arc::new(Oracle {
        item: ExternalId::new(fixture_input("LINEX_TEST_TASK_HTTP_REFRESH_RESOURCE")).unwrap(),
        trigger: ExternalId::new(fixture_input("LINEX_TEST_TASK_HTTP_REFRESH_TRIGGER")).unwrap(),
        open: scenario != "ineligible",
        reads: 0.into(),
        substitute: (scenario == "accepted").into(),
        hold: false.into(),
        entered: Notify::new(),
        released: Notify::new(),
    });
    let refresh = Arc::new(BrowserPlaneRefreshService {
        encryption: Arc::new(FixtureEncryption),
        factory: Arc::new(Factory(oracle.clone())),
        rate_policy: linex_provider_plane::PlaneAdapter::default_rate_policy(),
    });
    let f = task_http_clients_with_refresh(session, Some(refresh)).await;
    let task = fixture_input("LINEX_TEST_TASK_HTTP_REFRESH_TASK");
    let path = format!("/api/v1/organizations/{}/tasks/{task}", f.organization);
    let route = format!("{path}/commands/start");
    let head = send(&f.first, "GET", &path, &f.cookie, None, &[]).await;
    assert_eq!(head.status, StatusCode::OK);
    let etag = head.headers["etag"].to_str().unwrap();
    match scenario.as_str() {
        "limited" => verify_rate_limit(&f, &route, etag, &oracle).await,
        "ineligible" => verify_ineligibility(&f, &route, etag, &oracle).await,
        "accepted" => verify_accepted(&f, &route, etag, &oracle).await,
        _ => unreachable!(),
    }
    f.writer.close().await;
}

async fn verify_rate_limit(f: &super::TaskHttpClients, route: &str, etag: &str, oracle: &Oracle) {
    let denied = start(&f.second, route, &f.cookie, "refresh-rate-limited", etag).await;
    assert_eq!(
        denied.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{:?}",
        denied.body
    );
    assert_eq!(denied.body["error"]["code"], "provider_rate_limited");
    assert!(
        denied.headers["retry-after"]
            .to_str()
            .unwrap()
            .parse::<u32>()
            .unwrap()
            > 0
    );
    assert_eq!(oracle.reads.load(Ordering::SeqCst), 0);
}

async fn verify_ineligibility(
    f: &super::TaskHttpClients,
    route: &str,
    etag: &str,
    oracle: &Oracle,
) {
    for (app, key) in [
        (&f.first, "refresh-ineligible"),
        (&f.second, "refresh-retained-denial"),
    ] {
        let denied = start(app, route, &f.cookie, key, etag).await;
        assert_eq!(denied.status, StatusCode::CONFLICT, "{:?}", denied.body);
        assert_eq!(denied.body["error"]["code"], "project_not_ready");
        assert_eq!(oracle.reads.load(Ordering::SeqCst), 1);
    }
}

async fn verify_accepted(f: &super::TaskHttpClients, route: &str, etag: &str, oracle: &Oracle) {
    let viewer = fixture_input("LINEX_TEST_TASK_HTTP_VIEWER")
        .parse()
        .unwrap();
    let viewer_cookie = super::super::session(&f.writer, viewer, 0x72).await;
    let unauthorized = start(&f.second, route, &viewer_cookie, "refresh-viewer", etag).await;
    assert_eq!(unauthorized.status, StatusCode::FORBIDDEN);
    let stale = start(&f.first, route, &f.cookie, "refresh-stale", "\"rev-999\"").await;
    assert_eq!(stale.status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(oracle.reads.load(Ordering::SeqCst), 0);
    let substituted = start(&f.first, route, &f.cookie, "refresh-substituted", etag).await;
    assert_eq!(
        substituted.status,
        StatusCode::CONFLICT,
        "{:?}",
        substituted.body
    );
    assert_eq!(substituted.body["error"]["code"], "project_not_ready");
    assert_eq!(oracle.reads.load(Ordering::SeqCst), 1);
    oracle.substitute.store(false, Ordering::SeqCst);

    let actor: UserId = fixture_input("LINEX_TEST_TASK_HTTP_ACTOR").parse().unwrap();
    let revoked = super::super::session(&f.writer, actor, 0x71).await;
    oracle.hold.store(true, Ordering::SeqCst);
    let (pending, ()) = tokio::join!(
        start(&f.first, route, &revoked, "refresh-revoked", etag),
        async {
            tokio::time::timeout(
                std::time::Duration::from_secs(25),
                oracle.entered.notified(),
            )
            .await
            .unwrap();
            let logout = send(
                &f.second,
                "POST",
                "/api/v1/auth/logout",
                &revoked,
                Some(json!({})),
                &[],
            )
            .await;
            assert_eq!(logout.status, StatusCode::NO_CONTENT);
            oracle.released.notify_one();
        }
    );
    assert_eq!(pending.status, StatusCode::UNAUTHORIZED);
    assert_eq!(oracle.reads.load(Ordering::SeqCst), 2);

    let accepted = start(&f.first, route, &f.cookie, "refresh-accepted", etag).await;
    assert_eq!(accepted.status, StatusCode::ACCEPTED, "{:?}", accepted.body);
    let operation = accepted.headers["location"].to_str().unwrap();
    let pending = send(&f.second, "GET", operation, &f.cookie, None, &[]).await;
    assert_eq!(pending.status, StatusCode::OK);
    assert_eq!(pending.body["state"], "accepted");
    let replay = start(&f.second, route, &f.cookie, "refresh-accepted", etag).await;
    assert_eq!(replay.status, StatusCode::ACCEPTED);
    assert_eq!(replay.body, accepted.body);
    assert_eq!(oracle.reads.load(Ordering::SeqCst), 3);
}
