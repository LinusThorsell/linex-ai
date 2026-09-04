use std::{
    future::Future,
    io::{self, Write},
    net::SocketAddr,
    pin::Pin,
    str::FromStr,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::ConnectInfo,
    http::{HeaderMap, Method, Request, StatusCode},
    middleware,
    routing::get,
};
use linex_domain::CorrelationId;
use linex_manager::{
    http::{
        health::{ProbeStatus, ReadinessProbe},
        request_context::ProxyPolicy,
        router,
    },
    telemetry,
};
use serde_json::{Value, json};
use tower::ServiceExt;
use tracing_subscriber::fmt::MakeWriter;

#[derive(Clone, Copy, Debug)]
struct FixedProbe(ProbeStatus);

impl ReadinessProbe for FixedProbe {
    fn check(&self) -> Pin<Box<dyn Future<Output = ProbeStatus> + Send + '_>> {
        Box::pin(async { self.0 })
    }
}

fn app(status: ProbeStatus) -> Router {
    router(Arc::new(FixedProbe(status)), ProxyPolicy::default())
}

fn request(method: Method, uri: &str, body: &'static str) -> Request<Body> {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::from(body))
        .unwrap();
    request.extensions_mut().insert(ConnectInfo(
        SocketAddr::from_str("198.51.100.24:49152").unwrap(),
    ));
    request
}

async fn json_body(response: axum::response::Response) -> Value {
    serde_json::from_slice(&to_bytes(response.into_body(), 64 * 1024).await.unwrap()).unwrap()
}

fn authoritative_request_id(response: &axum::response::Response) -> CorrelationId {
    response
        .headers()
        .get("x-request-id")
        .unwrap()
        .to_str()
        .unwrap()
        .parse()
        .unwrap()
}

#[tokio::test]
async fn liveness_is_independent_of_database_readiness() {
    for readiness in [ProbeStatus::Unavailable, ProbeStatus::Unhealthy] {
        let response = app(readiness)
            .oneshot(request(Method::GET, "/health/live", ""))
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        authoritative_request_id(&response);
        assert_eq!(response.headers()["cache-control"], "no-store");
        assert_eq!(json_body(response).await, json!({ "status": "alive" }));
    }
}

#[tokio::test]
async fn readiness_is_truthful_for_each_database_probe_state() {
    for (probe, expected_status, expected_body) in [
        (
            ProbeStatus::Healthy,
            StatusCode::OK,
            json!({ "status": "ready" }),
        ),
        (
            ProbeStatus::Unavailable,
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "status": "not_ready" }),
        ),
        (
            ProbeStatus::Unhealthy,
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "status": "not_ready" }),
        ),
    ] {
        let response = app(probe)
            .oneshot(request(Method::GET, "/health/ready", ""))
            .await
            .unwrap();

        assert_eq!(response.status(), expected_status);
        authoritative_request_id(&response);
        assert_eq!(json_body(response).await, expected_body);
    }
}

#[tokio::test]
async fn caller_request_id_is_discarded_and_replaced_with_uuid_v7() {
    let mut request = request(Method::GET, "/health/live", "");
    request.headers_mut().insert(
        "x-request-id",
        "caller-controlled-request-id".parse().unwrap(),
    );

    let response = app(ProbeStatus::Unavailable)
        .oneshot(request)
        .await
        .unwrap();
    let authoritative = response.headers()["x-request-id"].to_str().unwrap();

    assert_ne!(authoritative, "caller-controlled-request-id");
    CorrelationId::from_str(authoritative).unwrap();
}

#[tokio::test]
async fn errors_expose_only_stable_safe_fields_and_the_authoritative_request_id() {
    for (method, uri, expected_status, expected_code) in [
        (
            Method::GET,
            "/api/v1/not-yet-implemented?private=source-detail",
            StatusCode::NOT_FOUND,
            "not_found",
        ),
        (
            Method::POST,
            "/health/live",
            StatusCode::METHOD_NOT_ALLOWED,
            "method_not_allowed",
        ),
    ] {
        let response = app(ProbeStatus::Unavailable)
            .oneshot(request(method, uri, "private-body-detail"))
            .await
            .unwrap();
        assert_eq!(response.status(), expected_status);
        let request_id = authoritative_request_id(&response).to_string();
        let body = json_body(response).await;

        assert_eq!(
            body,
            json!({
                "error": {
                    "code": expected_code,
                    "message": if expected_code == "not_found" {
                        "The requested resource was not found."
                    } else {
                        "The request method is not allowed."
                    },
                    "request_id": request_id,
                }
            })
        );
        assert!(!body.to_string().contains("private"));
    }
}

#[tokio::test]
async fn untrusted_peer_forwarding_spoofing_is_ignored() {
    let mut request = request(Method::GET, "/health/live", "");
    request
        .headers_mut()
        .insert("forwarded", "for=not-an-ip;proto=file".parse().unwrap());
    request
        .headers_mut()
        .insert("x-forwarded-for", "also-not-an-ip".parse().unwrap());

    let response = app(ProbeStatus::Unavailable)
        .oneshot(request)
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(json_body(response).await, json!({ "status": "alive" }));
}

#[tokio::test]
async fn forwarding_headers_are_removed_before_downstream_handlers() {
    async fn inspect(headers: HeaderMap) -> StatusCode {
        for name in [
            "forwarded",
            "x-forwarded-for",
            "x-forwarded-proto",
            "x-forwarded-host",
            "x-forwarded-port",
        ] {
            if headers.contains_key(name) {
                return StatusCode::INTERNAL_SERVER_ERROR;
            }
        }
        StatusCode::NO_CONTENT
    }

    let app = Router::new()
        .route("/inspect", get(inspect))
        .layer(middleware::from_fn_with_state(
            ProxyPolicy::default(),
            linex_manager::http::request_context::middleware,
        ));
    let mut request = request(Method::GET, "/inspect", "");
    for (name, value) in [
        ("forwarded", "for=203.0.113.10;proto=https"),
        ("x-forwarded-for", "203.0.113.10"),
        ("x-forwarded-proto", "https"),
        ("x-forwarded-host", "private.example.invalid"),
        ("x-forwarded-port", "443"),
    ] {
        request.headers_mut().insert(name, value.parse().unwrap());
    }

    let response = app.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn trusted_proxy_conflicting_forwarding_families_fail_closed() {
    let policy = ProxyPolicy::new(vec!["10.0.0.0/8".parse().unwrap()]);
    let app = router(Arc::new(FixedProbe(ProbeStatus::Unavailable)), policy);
    let mut request = Request::builder()
        .uri("/health/live")
        .header("forwarded", "for=203.0.113.10;proto=https")
        .header("x-forwarded-for", "203.0.113.11")
        .header("x-forwarded-proto", "https")
        .body(Body::empty())
        .unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from_str("10.0.0.4:49152").unwrap()));

    let response = app.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = json_body(response).await;
    assert_eq!(body["error"]["code"], "invalid_request");
}

#[tokio::test]
async fn missing_peer_metadata_fails_without_internal_detail() {
    let response = app(ProbeStatus::Unavailable)
        .oneshot(
            Request::builder()
                .uri("/health/live")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = json_body(response).await;
    assert_eq!(body["error"]["code"], "internal_error");
    assert_eq!(body.as_object().unwrap().len(), 1);
    assert_eq!(body["error"].as_object().unwrap().len(), 3);
}

#[derive(Clone, Debug, Default)]
struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

struct CaptureGuard(Arc<Mutex<Vec<u8>>>);

impl Write for CaptureGuard {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'writer> MakeWriter<'writer> for CaptureWriter {
    type Writer = CaptureGuard;

    fn make_writer(&'writer self) -> Self::Writer {
        CaptureGuard(Arc::clone(&self.0))
    }
}

#[tokio::test]
async fn tracing_uses_only_allowlisted_fields_and_never_raw_request_inputs() {
    const QUERY_CANARY: &str = "LINEX_TRACE_QUERY_CANARY_101";
    const HEADER_CANARY: &str = "LINEX_TRACE_HEADER_CANARY_202";
    const COOKIE_CANARY: &str = "LINEX_TRACE_COOKIE_CANARY_303";
    const BODY_CANARY: &str = "LINEX_TRACE_BODY_CANARY_404";
    const AUTH_CANARY: &str = "LINEX_TRACE_AUTH_CANARY_505";
    let capture = CaptureWriter::default();
    let subscriber = telemetry::subscriber("linex_manager=trace", capture.clone()).unwrap();
    tracing::subscriber::set_global_default(subscriber).unwrap();
    let mut request = request(
        Method::POST,
        &format!("/api/v1?payload={QUERY_CANARY}"),
        BODY_CANARY,
    );
    request
        .headers_mut()
        .insert("x-arbitrary-input", HEADER_CANARY.parse().unwrap());
    request.headers_mut().insert(
        "cookie",
        format!("session={COOKIE_CANARY}").parse().unwrap(),
    );
    request.headers_mut().insert(
        "authorization",
        format!("Bearer {AUTH_CANARY}").parse().unwrap(),
    );

    let response = app(ProbeStatus::Unavailable)
        .oneshot(request)
        .await
        .unwrap();
    let response_text = String::from_utf8(
        to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    let tracing_text = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();

    for canary in [
        QUERY_CANARY,
        HEADER_CANARY,
        COOKIE_CANARY,
        BODY_CANARY,
        AUTH_CANARY,
    ] {
        assert!(!response_text.contains(canary));
        assert!(!tracing_text.contains(canary));
    }
    assert!(tracing_text.contains("http_request"));
    assert!(tracing_text.contains("request_id"));
    assert!(tracing_text.contains("status_code"));
    assert!(tracing_text.contains("/api/v1"));
}
