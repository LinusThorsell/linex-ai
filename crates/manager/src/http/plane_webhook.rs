//! Bounded Plane admission and durable-delivery acknowledgement.
use super::{error::ApiError, request_context::RequestMetadata};
use axum::{
    Extension,
    body::Bytes,
    extract::{
        Path, Request, State,
        rejection::{BytesRejection, PathRejection},
    },
    http::{HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::{
    AuthFailure, PreAuthRateLimiter, TenancyFailure,
    plane_ingestion::PlaneIngestionService,
    project_setup::webhook::{ProjectWebhookService, WebhookProbe},
};
use linex_domain::{CorrelationId, ErrorCode};
use sha2::{Digest, Sha256};
use std::sync::Arc;
#[derive(Clone)]
pub struct PlaneWebhookState {
    pub service: Arc<ProjectWebhookService>,
    pub ingestion: Option<Arc<PlaneIngestionService>>,
    pub rate_limiter: Arc<dyn PreAuthRateLimiter>,
}
pub async fn admission(
    State(state): State<PlaneWebhookState>,
    Extension(id): Extension<CorrelationId>,
    Extension(metadata): Extension<RequestMetadata>,
    request: Request,
    next: Next,
) -> Response {
    // Reuse the existing durable per-IP webhook budget across both providers.
    // The persisted legacy bucket name does not confer provider authority.
    match state
        .rate_limiter
        .check(&metadata.client_ip.to_string(), "github_webhook")
        .await
    {
        Ok(()) => next.run(request).await,
        Err(AuthFailure::RateLimited(retry)) => {
            ApiError::with_retry_after(ErrorCode::RateLimited, id, retry.get()).into_response()
        }
        Err(_) => ApiError::new(ErrorCode::ServiceUnavailable, id).into_response(),
    }
}
fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    if values.next().is_some() {
        None
    } else {
        Some(value)
    }
}
#[utoipa::path(post,path="/webhooks/plane/{locator}",operation_id="plane_setup_delivery",tag="project-setup",params(("locator"=String,Path,description="Opaque project routing locator; never authentication"),("X-Plane-Delivery"=String,Header),("X-Plane-Event"=String,Header),("X-Plane-Signature"=String,Header)),request_body(content=serde_json::Value,content_type="application/json",description="Exact signed bytes, at most 1 MiB"),responses((status=200,description="Delivery durably accepted"),(status=400,body=super::error::ApiErrorEnvelope),(status=429,body=super::error::ApiErrorEnvelope),(status=503,body=super::error::ApiErrorEnvelope,description="Durable ingestion unavailable")))]
/// # Errors
/// Returns a safe envelope for protocol, admission or storage failure.
pub async fn delivery(
    State(state): State<PlaneWebhookState>,
    Extension(id): Extension<CorrelationId>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<StatusCode, ApiError> {
    let invalid = || ApiError::new(ErrorCode::InvalidRequest, id);
    let Path(locator) = path.map_err(|_| invalid())?;
    let locator = if locator.len() == 43 {
        URL_SAFE_NO_PAD.decode(&locator).ok()
    } else {
        None
    }
    .filter(|b| b.len() == 32)
    .ok_or_else(invalid)?;
    let content_type = header(&headers, "content-type").ok_or_else(invalid)?;
    if content_type.len() > 128 {
        return Err(invalid());
    }
    let mut content_type = content_type.split(';').map(str::trim);
    if !content_type
        .next()
        .is_some_and(|v| v.eq_ignore_ascii_case("application/json"))
        || content_type.next().is_some_and(|v| {
            !v.eq_ignore_ascii_case("charset=utf-8") && !v.eq_ignore_ascii_case("charset=\"utf-8\"")
        })
        || content_type.next().is_some()
        || (headers.contains_key("content-encoding")
            && !header(&headers, "content-encoding")
                .is_some_and(|v| v.eq_ignore_ascii_case("identity")))
    {
        return Err(invalid());
    }
    let body = body.map_err(|_| invalid())?;
    let probe = WebhookProbe {
        delivery_id: header(&headers, "x-plane-delivery").ok_or_else(invalid)?,
        event: header(&headers, "x-plane-event").ok_or_else(invalid)?,
        signature: header(&headers, "x-plane-signature").ok_or_else(invalid)?,
        body: &body,
    };
    if probe.event.len() > 32 || probe.delivery_id.len() > 36 || probe.signature.len() > 64 {
        return Err(invalid());
    }
    let hash = Sha256::digest(locator).into();
    let unavailable = || ApiError::new(ErrorCode::ServiceUnavailable, id);
    let Some(ingestion) = state.ingestion else {
        let _ = state.service.observe(hash, probe).await;
        return Err(unavailable());
    };
    ingestion
        .ingest(hash, id, probe)
        .await
        .map_err(|failure| match failure {
            TenancyFailure::Forbidden | TenancyFailure::InvalidInput | TenancyFailure::NotFound => {
                invalid()
            }
            _ => unavailable(),
        })?;
    Ok(StatusCode::OK)
}
