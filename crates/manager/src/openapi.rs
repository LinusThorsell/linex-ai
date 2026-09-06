//! Deterministic `OpenAPI` emission from Rust transport contracts.

use utoipa::OpenApi;

use crate::http::{
    auth::{
        CreateGitHubAuthorizationRequest, CreateGitHubAuthorizationResponse, CsrfTokenResponse,
        CurrentUserResponse, LoginCompletionResponse, LoginCompletionStatus, LogoutRequest,
        OrganizationAccessDto, VerifiedEmailStatusDto,
    },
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
    paths(
        crate::http::health::liveness,
        crate::http::health::readiness,
        crate::http::auth::create_authorization,
        crate::http::auth::callback,
        crate::http::auth::consume_completion,
        crate::http::auth::me,
        crate::http::auth::csrf_token,
        crate::http::auth::logout
    ),
    components(schemas(
        ApiErrorBody,
        ApiErrorEnvelope,
        HealthResponse,
        HealthStatus,
        CreateGitHubAuthorizationRequest,
        CreateGitHubAuthorizationResponse,
        LoginCompletionResponse,
        LoginCompletionStatus,
        CurrentUserResponse,
        CsrfTokenResponse,
        LogoutRequest,
        VerifiedEmailStatusDto,
        OrganizationAccessDto
    )),
    tags(
        (name = "health", description = "Manager process and traffic-admission health"),
        (name = "authentication", description = "Browser-bound GitHub OAuth identity")
    )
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
