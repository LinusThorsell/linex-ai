use axum::{
    body::{Body, to_bytes},
    extract::ConnectInfo,
    http::{Request, StatusCode},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::{
    AuthFailure, BoxFuture, PreAuthRateLimiter, ProtocolSecret, RetryAfterSeconds, TenancyFailure,
    connections::{
        CredentialBinding, CredentialEncryption, EncryptedCredential, EncryptionFailure,
    },
    project_setup::{service::webhook_secret_binding, webhook::*},
};
use linex_domain::{
    CredentialVersionId, OrganizationId, ProjectId, ProviderConnectionId, Revision,
};
use linex_manager::http::{
    browser_security::BrowserSecurityPolicy,
    health::{ProbeStatus, ReadinessProbe},
    plane_webhook::PlaneWebhookState,
    request_context::ProxyPolicy,
    router_with_provider_ingress,
};
use linex_provider_plane::PlaneSetupWebhookVerifier;
use ring::hmac;
use sha2::{Digest, Sha256};
use std::{
    fmt::Write as _,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};
use tower::ServiceExt;
const SECRET: &[u8] = b"synthetic-plane-setup-http-secret";
const DELIVERY: &str = "30000000-0000-4000-8000-000000000001";
const PROJECT: &str = "10000000-0000-4000-8000-000000000001";
struct Healthy;
impl ReadinessProbe for Healthy {
    fn check(&self) -> BoxFuture<'_, ProbeStatus> {
        Box::pin(async { ProbeStatus::Healthy })
    }
}
struct Repository {
    snapshot: WebhookVerificationSnapshot,
    lookups: AtomicUsize,
    receipts: AtomicUsize,
}
impl Repository {
    fn new() -> Self {
        Self {
            snapshot: WebhookVerificationSnapshot {
                organization_id: OrganizationId::generate(),
                project_id: ProjectId::generate(),
                project_revision: Revision::new(4).unwrap(),
                settings_id: None,
                secret_version: CredentialVersionId::generate(),
                encrypted: EncryptedCredential {
                    algorithm: "AES-256-GCM".into(),
                    key_version: "test-key".into(),
                    nonce: vec![1; 12],
                    ciphertext: vec![2; 48],
                },
                plane_connection_id: ProviderConnectionId::generate(),
                plane_connection_revision: Revision::new(1).unwrap(),
                plane_project_id: linex_application::ports::providers::ExternalId::new(PROJECT)
                    .unwrap(),
                locator_hash: Sha256::digest([7; 32]).into(),
            },
            lookups: AtomicUsize::new(0),
            receipts: AtomicUsize::new(0),
        }
    }
}
impl ProjectWebhookIngressRepository for Repository {
    fn lookup(
        &self,
        hash: [u8; 32],
    ) -> BoxFuture<'_, Result<Option<WebhookVerificationSnapshot>, TenancyFailure>> {
        Box::pin(async move {
            self.lookups.fetch_add(1, Ordering::SeqCst);
            Ok((hash == self.snapshot.locator_hash).then(|| self.snapshot.clone()))
        })
    }
    fn record_authenticated(
        &self,
        proof: VerifiedSetupDelivery,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            assert_eq!(proof.snapshot().project_id, self.snapshot.project_id);
            assert_eq!(proof.observation().project_id.as_str(), PROJECT);
            assert_eq!(proof.observation().delivery_id.as_str(), DELIVERY);
            self.receipts.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
    }
}
struct Encryption(CredentialBinding);
impl CredentialEncryption for Encryption {
    fn encrypt(
        &self,
        _: CredentialBinding,
        _: &ProtocolSecret,
    ) -> Result<EncryptedCredential, EncryptionFailure> {
        panic!("ingress never encrypts or writes credentials")
    }
    fn decrypt(
        &self,
        binding: CredentialBinding,
        _: &EncryptedCredential,
    ) -> Result<ProtocolSecret, EncryptionFailure> {
        assert_eq!(binding, self.0);
        Ok(ProtocolSecret::new(SECRET.to_vec()))
    }
    fn key_versions(&self) -> Vec<String> {
        vec!["test-key".into()]
    }
}
#[derive(Default)]
struct Limiter(AtomicBool);
impl PreAuthRateLimiter for Limiter {
    fn check(&self, _: &str, kind: &'static str) -> BoxFuture<'_, Result<(), AuthFailure>> {
        assert_eq!(kind, "github_webhook");
        Box::pin(async {
            if self.0.load(Ordering::SeqCst) {
                Err(AuthFailure::RateLimited(
                    RetryAfterSeconds::new(60).unwrap(),
                ))
            } else {
                Ok(())
            }
        })
    }
}
fn app(repo: Arc<Repository>, limiter: Arc<Limiter>) -> axum::Router {
    let binding = webhook_secret_binding(
        repo.snapshot.organization_id,
        repo.snapshot.project_id,
        repo.snapshot.secret_version,
    );
    router_with_provider_ingress(
        Arc::new(Healthy),
        ProxyPolicy::default(),
        None,
        BrowserSecurityPolicy::development(),
        None,
        Some(PlaneWebhookState {
            ingestion: None,
            service: Arc::new(ProjectWebhookService {
                repository: repo,
                encryption: Arc::new(Encryption(binding)),
                verifier: Arc::new(PlaneSetupWebhookVerifier),
            }),
            rate_limiter: limiter,
        }),
    )
}
fn signature(body: &str) -> String {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, SECRET), body.as_bytes())
        .as_ref()
        .iter()
        .fold(String::new(), |mut s, b| {
            write!(s, "{b:02x}").unwrap();
            s
        })
}
fn request(locator: [u8; 32], event: &str, body: &str, sig: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(format!(
            "/webhooks/plane/{}",
            URL_SAFE_NO_PAD.encode(locator)
        ))
        .header("content-type", "application/json")
        .header("x-plane-delivery", DELIVERY)
        .header("x-plane-event", event)
        .header("x-plane-signature", sig)
        .extension(ConnectInfo(
            "127.0.0.1:4567".parse::<std::net::SocketAddr>().unwrap(),
        ))
        .body(Body::from(body.to_owned()))
        .unwrap()
}
async fn assert_safe(response: axum::response::Response, status: StatusCode) {
    assert_eq!(response.status(), status);
    assert!(response.headers().contains_key("x-request-id"));
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(value["error"]["code"].is_string());
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    for marker in [
        "synthetic",
        PROJECT,
        DELIVERY,
        &URL_SAFE_NO_PAD.encode([7; 32]),
    ] {
        assert!(!text.contains(marker));
    }
}
#[tokio::test]
async fn signed_legacy_and_v2_deliveries_record_authentication_but_always_return_503() {
    let repo = Arc::new(Repository::new());
    let app = app(repo.clone(), Arc::new(Limiter::default()));
    for (event, body) in [
        (
            "issue",
            serde_json::json!({"event":"issue","action":"updated","data":{"project":PROJECT}}),
        ),
        (
            "workitem.updated",
            serde_json::json!({"version":"v2","event":"workitem.updated","delivery_id":DELIVERY,"event_id":"40000000-0000-4000-8000-000000000001","data":{"project_id":PROJECT}}),
        ),
    ] {
        let body = body.to_string();
        assert_safe(
            app.clone()
                .oneshot(request([7; 32], event, &body, &signature(&body)))
                .await
                .unwrap(),
            StatusCode::SERVICE_UNAVAILABLE,
        )
        .await;
    }
    assert_eq!(repo.receipts.load(Ordering::SeqCst), 2);
    let body = serde_json::json!({"event":"issue","action":"updated","data":{"project":PROJECT}})
        .to_string();
    let sig = signature(&body);
    for request in [
        request([7; 32], "issue", &format!("{body} "), &sig),
        request([7; 32], "issue", &body, "bad"),
        request([8; 32], "issue", &body, &sig),
        request([7; 32], "issue", "invalid", &signature("invalid")),
        request([7; 32], "workitem.updated", &body, &sig),
    ] {
        assert_safe(
            app.clone().oneshot(request).await.unwrap(),
            StatusCode::SERVICE_UNAVAILABLE,
        )
        .await;
    }
    assert_eq!(repo.receipts.load(Ordering::SeqCst), 2);
}
#[tokio::test]
async fn admission_and_bounded_extractors_precede_lookup_or_signature_work() {
    let repo = Arc::new(Repository::new());
    let limiter = Arc::new(Limiter::default());
    let app = app(repo.clone(), limiter.clone());
    limiter.0.store(true, Ordering::SeqCst);
    let response = app
        .clone()
        .oneshot(request([7; 32], "issue", "bad", "bad"))
        .await
        .unwrap();
    assert_eq!(response.headers()["retry-after"], "60");
    assert_safe(response, StatusCode::TOO_MANY_REQUESTS).await;
    assert_eq!(repo.lookups.load(Ordering::SeqCst), 0);
    limiter.0.store(false, Ordering::SeqCst);
    let mut duplicate = request([7; 32], "issue", "bad", "bad");
    duplicate
        .headers_mut()
        .append("x-plane-event", "issue".parse().unwrap());
    let mut compressed = request([7; 32], "issue", "bad", "bad");
    compressed
        .headers_mut()
        .insert("content-encoding", "gzip".parse().unwrap());
    let mut wrong_type = request([7; 32], "issue", "bad", "bad");
    wrong_type
        .headers_mut()
        .insert("content-type", "text/plain".parse().unwrap());
    for request in [
        duplicate,
        compressed,
        wrong_type,
        request([7; 32], "issue", &"x".repeat(1_048_577), "bad"),
    ] {
        assert_safe(
            app.clone().oneshot(request).await.unwrap(),
            StatusCode::BAD_REQUEST,
        )
        .await;
    }
    assert_eq!(repo.lookups.load(Ordering::SeqCst), 0);
    assert_eq!(repo.receipts.load(Ordering::SeqCst), 0);
}
