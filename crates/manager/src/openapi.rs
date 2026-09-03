//! Deterministic `OpenAPI` emission from Rust transport contracts.

use utoipa::OpenApi;

use crate::http::{
    error::{ApiErrorBody, ApiErrorEnvelope},
    health::{HealthResponse, HealthStatus},
};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Linex Manager API",
        version = "1.0.0",
        description = "Versioned public Manager contract and operational health endpoints",
        license(name = "PolyForm Shield License 1.0.0", url = "https://polyformproject.org/licenses/shield/1.0.0/")
    ),
    paths(crate::http::health::liveness, crate::http::health::readiness),
    components(schemas(
        ApiErrorBody,
        ApiErrorEnvelope,
        HealthResponse,
        HealthStatus
    )),
    tags((name = "health", description = "Manager process and traffic-admission health"))
)]
struct ManagerApi;

/// Return canonical pretty JSON with LF and exactly one terminal newline.
///
/// # Errors
///
/// Returns a serialization error if the in-memory contract cannot be encoded.
pub fn canonical_json() -> Result<String, serde_json::Error> {
    let mut output = serde_json::to_string_pretty(&ManagerApi::openapi())?;
    output.push('\n');
    Ok(output)
}
