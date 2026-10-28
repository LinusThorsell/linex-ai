//! Viewer-safe project HTTP projection.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State, rejection::PathRejection},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
};
use linex_application::{
    ProjectAuthorizationRepository, ProjectProjectionRepository, ViewProjectOperationalStatus,
    ViewerProjectProjection, authorize_project,
};
use linex_domain::{CorrelationId, ErrorCode, ProjectId, UtcTimestamp};
use serde::Serialize;
use utoipa::ToSchema;

use crate::auth::AuthState;

use super::{
    browser_session::AuthenticatedBrowser,
    error::{ApiError, ApiErrorEnvelope},
    organizations::{authenticated, tenancy_error},
};

/// Operational project data safe for a Viewer response.
///
/// This transport type deliberately has no source, repository, provider,
/// credential, prompt, log, attachment, or artifact fields.
#[derive(Debug, Serialize, ToSchema)]
pub struct ViewerProjectResponse {
    #[schema(value_type = String, format = "uuid")]
    pub id: ProjectId,
    pub display_name: String,
    pub state: super::project_management::ProjectLifecycleDto,
    pub revision: i64,
    #[schema(value_type = String, format = "date-time")]
    pub created_at: UtcTimestamp,
}

impl From<ViewerProjectProjection> for ViewerProjectResponse {
    fn from(value: ViewerProjectProjection) -> Self {
        Self {
            id: value.project_id,
            display_name: value.name.as_str().into(),
            state: value.lifecycle.into(),
            revision: value.revision.get(),
            created_at: value.created_at,
        }
    }
}

fn authorization_repository(
    state: &AuthState,
    request_id: CorrelationId,
) -> Result<Arc<dyn ProjectAuthorizationRepository>, ApiError> {
    state
        .project_authorization
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))
}

fn projection_repository(
    state: &AuthState,
    request_id: CorrelationId,
) -> Result<Arc<dyn ProjectProjectionRepository>, ApiError> {
    state
        .project_projections
        .clone()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, request_id))
}

/// Read the minimal operational project projection available to a Viewer.
#[utoipa::path(
    get,
    path = "/api/v1/projects/{project_id}",
    tag = "projects",
    params(("project_id" = String, Path)),
    responses(
        (status = 200, body = ViewerProjectResponse),
        (status = 403, body = ApiErrorEnvelope),
        (status = 404, body = ApiErrorEnvelope)
    )
)]
pub(crate) async fn get_project(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    project_id: Result<Path<String>, PathRejection>,
) -> Result<Response, ApiError> {
    let project_id = project_id
        .map(|Path(value)| value)
        .map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))?
        .parse::<ProjectId>()
        .map_err(|_| ApiError::new(ErrorCode::NotFound, request_id))?;
    let grant = authorize_project::<ViewProjectOperationalStatus>(
        authorization_repository(&state, request_id)?.as_ref(),
        authenticated(&browser, request_id),
        project_id,
    )
    .await
    .map_err(|error| tenancy_error(error, request_id))?;
    let projection = projection_repository(&state, request_id)?
        .viewer_project(grant)
        .await
        .map_err(|error| tenancy_error(error, request_id))?;
    let revision = projection.revision.get();
    let mut response = Json(ViewerProjectResponse::from(projection)).into_response();
    response.headers_mut().insert(
        header::ETAG,
        HeaderValue::from_str(&format!("\"rev-{revision}\"")).expect("numeric revision"),
    );
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewer_json_snapshot_contains_only_operational_fields() {
        let project = ViewerProjectResponse {
            id: ProjectId::generate(),
            display_name: "Project".into(),
            state: super::super::project_management::ProjectLifecycleDto::Draft,
            revision: 1,
            created_at: UtcTimestamp::from_unix_timestamp_micros(1_700_000_000_000_000).unwrap(),
        };
        let value = serde_json::to_value(project).unwrap();
        let object = value.as_object().unwrap();
        assert_eq!(object.len(), 5);
        assert!(object.contains_key("id"));
        assert_eq!(object.get("created_at").unwrap(), "2023-11-14T22:13:20Z");
        for forbidden in [
            "source",
            "repository",
            "provider",
            "credential",
            "secret",
            "prompt",
            "log",
            "attachment",
            "artifact",
        ] {
            assert!(
                !value.to_string().to_ascii_lowercase().contains(forbidden),
                "Viewer payload contains forbidden field fragment {forbidden}"
            );
        }
    }
}
