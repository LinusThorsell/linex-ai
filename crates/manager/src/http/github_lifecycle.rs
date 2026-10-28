//! Raw signed GitHub lifecycle deliveries; no browser or collaboration workflow.
use super::{error::ApiError, organizations::tenancy_error};
use axum::{
    Extension,
    body::Bytes,
    extract::{Request, State, rejection::BytesRejection},
    http::{HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use linex_application::{
    AuthFailure, PreAuthRateLimiter, git_connections::lifecycle::GitLifecycleService,
};
use linex_domain::{CorrelationId, ErrorCode};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// App ingress is independent of human OAuth configuration.
#[derive(Clone)]
pub struct GitLifecycleState {
    pub service: Arc<GitLifecycleService>,
    pub rate_limiter: Arc<dyn PreAuthRateLimiter>,
}

/// Admit before reading a body, hashing, verifying signatures or routing replays.
pub async fn admission(
    State(state): State<GitLifecycleState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(metadata): Extension<super::request_context::RequestMetadata>,
    request: Request,
    next: Next,
) -> Response {
    match state
        .rate_limiter
        .check(&metadata.client_ip.to_string(), "github_webhook")
        .await
    {
        Ok(()) => next.run(request).await,
        Err(AuthFailure::RateLimited(retry)) => {
            ApiError::with_retry_after(ErrorCode::RateLimited, request_id, retry.get())
                .into_response()
        }
        Err(_) => ApiError::new(ErrorCode::ServiceUnavailable, request_id).into_response(),
    }
}

fn one_header<'a>(
    headers: &'a HeaderMap,
    name: &str,
    id: CorrelationId,
) -> Result<&'a str, ApiError> {
    let mut values = headers.get_all(name).iter();
    let value = values
        .next()
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ApiError::new(ErrorCode::InvalidRequest, id))?;
    if values.next().is_some() {
        return Err(ApiError::new(ErrorCode::InvalidRequest, id));
    }
    Ok(value)
}

#[utoipa::path(post,path="/api/v1/webhooks/github",operation_id="github_lifecycle_delivery",tag="github-connections",
    params(("X-GitHub-Delivery"=String,Header,description="One canonical delivery UUID"),("X-GitHub-Event"=String,Header,description="One registered event name"),("X-Hub-Signature-256"=String,Header,description="HMAC-SHA256 of the exact raw request body")),
    request_body(content=serde_json::Value,content_type="application/json",description="Original signed webhook bytes; at most 1 MiB. Raw payloads are never persisted."),
    responses((status=204,description="Verified lifecycle invalidation durably recorded"),(status=400,body=super::error::ApiErrorEnvelope),(status=429,body=super::error::ApiErrorEnvelope,headers(("Retry-After"=u32,description="Seconds until webhook admission resets"))),(status=503,body=super::error::ApiErrorEnvelope)))]
/// # Errors
/// Rejects ambiguous headers, oversized bodies and invalid signatures through
/// the stable public envelope, without reflecting webhook material.
pub async fn delivery(
    State(state): State<GitLifecycleState>,
    Extension(request_id): Extension<CorrelationId>,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
) -> Result<StatusCode, ApiError> {
    let content_type = one_header(&headers, "content-type", request_id)?;
    if !content_type
        .split(';')
        .next()
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
    {
        return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
    }
    let body = body.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
    let delivery = one_header(&headers, "x-github-delivery", request_id)?;
    let event = one_header(&headers, "x-github-event", request_id)?;
    let signature = one_header(&headers, "x-hub-signature-256", request_id)?;
    state
        .service
        .handle(
            request_id,
            delivery,
            event,
            signature,
            &body,
            Sha256::digest(&body).into(),
        )
        .await
        .map_err(|e| tenancy_error(e, request_id))?;
    Ok(StatusCode::NO_CONTENT)
}
