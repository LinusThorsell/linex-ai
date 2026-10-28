use axum::{
    body::{Body, to_bytes},
    extract::ConnectInfo,
    http::{Request, StatusCode},
};
use linex_application::{
    AuthFailure, BoxFuture, Page, PreAuthRateLimiter, ProtocolSecret, RetryAfterSeconds,
    TenancyFailure,
    git_connections::lifecycle::{
        GitInvalidation, GitLifecycleRepository, GitLifecycleRoute, GitLifecycleScope,
        GitLifecycleService, VerifiedGitLifecycle,
    },
};
use linex_manager::http::{
    browser_security::BrowserSecurityPolicy,
    github_lifecycle::GitLifecycleState,
    health::{ProbeStatus, ReadinessProbe},
    request_context::ProxyPolicy,
    router_with_github_lifecycle,
};
use linex_provider_github::GitHubAppWebhookVerifier;
use ring::hmac;
use std::fmt::Write as _;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tower::ServiceExt;

struct Healthy;
impl ReadinessProbe for Healthy {
    fn check(&self) -> BoxFuture<'_, ProbeStatus> {
        Box::pin(async { ProbeStatus::Healthy })
    }
}
#[derive(Default)]
struct Routes(AtomicUsize);
impl GitLifecycleRepository for Routes {
    fn routes<'a>(
        &'a self,
        proof: &'a VerifiedGitLifecycle,
        _: Option<GitLifecycleRoute>,
    ) -> BoxFuture<'a, Result<Page<GitLifecycleRoute>, TenancyFailure>> {
        assert_eq!(proof.app_id(), 7);
        assert_eq!(proof.event().installation_id.as_str(), "123");
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {
            Ok(Page {
                items: Vec::new(),
                has_more: false,
            })
        })
    }
    fn apply(
        &self,
        _: GitLifecycleScope,
        _: GitInvalidation,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        panic!("empty directory cannot apply tenant changes")
    }
}
const SECRET: &[u8] = b"synthetic-lifecycle-http-secret";
const DELIVERY: &str = "abcdef01-1234-4321-8765-123456789abc";
fn body() -> String {
    serde_json::json!({"action":"suspend","installation":{"id":123,"app_id":7,"account":{"id":88,"login":"example"},"repository_selection":"selected","permissions":{"metadata":"read"},"suspended_at":null}}).to_string()
}
fn signature(body: &str) -> String {
    let mac = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, SECRET), body.as_bytes());
    mac.as_ref()
        .iter()
        .fold("sha256=".to_owned(), |mut out, byte| {
            write!(out, "{byte:02x}").unwrap();
            out
        })
}
fn app(routes: Arc<Routes>) -> axum::Router {
    limited_app(routes, Arc::new(Limiter::new(600)))
}
fn limited_app(routes: Arc<Routes>, limiter: Arc<Limiter>) -> axum::Router {
    router_with_github_lifecycle(
        Arc::new(Healthy),
        ProxyPolicy::default(),
        None,
        BrowserSecurityPolicy::development(),
        Some(GitLifecycleState {
            rate_limiter: limiter,
            service: Arc::new(GitLifecycleService {
                app_id: 7,
                verifier: Arc::new(
                    GitHubAppWebhookVerifier::new(7, ProtocolSecret::new(SECRET.to_vec())).unwrap(),
                ),
                repository: routes,
            }),
        }),
    )
}
fn request(body: String, event: &str, signature: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/api/v1/webhooks/github")
        .header("content-type", "application/json")
        .header("x-github-delivery", DELIVERY)
        .header("x-github-event", event)
        .header("x-hub-signature-256", signature)
        .extension(ConnectInfo(
            "127.0.0.1:4567".parse::<std::net::SocketAddr>().unwrap(),
        ))
        .body(Body::from(body))
        .unwrap()
}
#[tokio::test]
async fn app_only_ingress_authenticates_raw_deliveries_before_any_routing() {
    let routes = Arc::new(Routes::default());
    let app = app(routes.clone());
    let body = body();
    let sig = signature(&body);
    let response = app
        .clone()
        .oneshot(request(body.clone(), "installation", &sig))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(routes.0.load(Ordering::SeqCst), 1);
    let response = app
        .clone()
        .oneshot(request(body.clone(), "push", &sig))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(routes.0.load(Ordering::SeqCst), 1);
    for request in [
        request(body.clone(), "installation", "sha256=bad"),
        request(format!("{body} "), "installation", &sig),
        request("malformed".to_owned(), "installation", &sig),
        request("x".repeat(1_048_577), "installation", &sig),
    ] {
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(value["error"]["code"].is_string());
        assert!(!String::from_utf8_lossy(&bytes).contains("synthetic"));
    }
    assert_eq!(routes.0.load(Ordering::SeqCst), 1);
}
#[tokio::test]
async fn ambiguous_webhook_headers_are_rejected_with_the_api_error_envelope() {
    let routes = Arc::new(Routes::default());
    let app = app(routes.clone());
    let body = body();
    let sig = signature(&body);
    for name in [
        "content-type",
        "x-github-delivery",
        "x-github-event",
        "x-hub-signature-256",
    ] {
        let mut req = request(body.clone(), "installation", &sig);
        req.headers_mut().append(name, "duplicate".parse().unwrap());
        let response = app.clone().oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert!(
            serde_json::from_slice::<serde_json::Value>(
                &to_bytes(response.into_body(), 4096).await.unwrap()
            )
            .unwrap()["error"]["code"]
                .is_string()
        );
    }
    let mut wrong_type = request(body.clone(), "installation", &sig);
    wrong_type.headers_mut().insert(
        "content-type",
        "application/x-www-form-urlencoded".parse().unwrap(),
    );
    assert_eq!(
        app.oneshot(wrong_type).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(routes.0.load(Ordering::SeqCst), 0);
}

struct Limiter {
    calls: AtomicUsize,
    limit: usize,
    unavailable: bool,
}
impl Limiter {
    fn new(limit: usize) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            limit,
            unavailable: false,
        }
    }
}
impl PreAuthRateLimiter for Limiter {
    fn check(&self, client_ip: &str, kind: &'static str) -> BoxFuture<'_, Result<(), AuthFailure>> {
        assert_eq!(client_ip, "127.0.0.1");
        assert_eq!(kind, "github_webhook");
        let count = self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            if self.unavailable {
                Err(AuthFailure::PersistenceUnavailable)
            } else if count >= self.limit {
                Err(AuthFailure::RateLimited(
                    RetryAfterSeconds::new(37).unwrap(),
                ))
            } else {
                Ok(())
            }
        })
    }
}

#[tokio::test]
async fn app_only_ingress_limits_unsigned_bodies_and_signed_replays_across_routers() {
    let routes = Arc::new(Routes::default());
    let limiter = Arc::new(Limiter::new(2));
    let first = limited_app(routes.clone(), limiter.clone());
    let second = limited_app(routes.clone(), limiter.clone());
    let payload = body();
    let sig = signature(&payload);
    assert_eq!(
        first
            .clone()
            .oneshot(request(payload.clone(), "installation", &sig))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        second
            .clone()
            .oneshot(request(payload.clone(), "installation", "sha256=bad"))
            .await
            .unwrap()
            .status(),
        StatusCode::BAD_REQUEST
    );
    for (app, payload) in [(first, payload), (second, "x".repeat(1_048_577))] {
        let mut req = request(payload, "installation", &sig);
        // Direct clients cannot rotate admission keys with forwarding headers.
        req.headers_mut()
            .insert("x-forwarded-for", "203.0.113.8".parse().unwrap());
        let response = app.oneshot(req).await.unwrap();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()["retry-after"], "37");
        let request_id = response.headers()["x-request-id"]
            .to_str()
            .unwrap()
            .to_owned();
        let value: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(value["error"]["code"], "rate_limited");
        assert_eq!(value["error"]["request_id"], request_id);
    }
    assert_eq!(limiter.calls.load(Ordering::SeqCst), 4);
    assert_eq!(routes.0.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn webhook_admission_fails_closed_when_persistence_is_unavailable() {
    let routes = Arc::new(Routes::default());
    let limiter = Arc::new(Limiter {
        unavailable: true,
        ..Limiter::new(600)
    });
    let response = limited_app(routes.clone(), limiter)
        .oneshot(request("x".repeat(1_048_577), "installation", "sha256=bad"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    let value: serde_json::Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(value["error"]["code"], "service_unavailable");
    assert_eq!(routes.0.load(Ordering::SeqCst), 0);
}
