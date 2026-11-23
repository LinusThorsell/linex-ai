//! Authorized conditional settings operations; stable safe failures.
pub mod dto;
use super::{
    browser_session::AuthenticatedBrowser,
    conditional::{parse_if_match, parse_reason},
    error::{ApiError, ApiErrorEnvelope},
    organizations::{admin_context, conditional_error},
    plane_connections::AccessPath,
    project_management::{grant, scope, versioned},
};
use crate::auth::AuthState;
use axum::{
    Extension, Json,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
    response::Response,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use dto::{
    CurrentSettingsResponse, ReplaceSettingsRequest, SettingsHistoryQuery, SettingsHistoryResponse,
    SettingsRevisionResponse,
};
use linex_application::{
    PlatformScope,
    project_settings::{
        CurrentProjectSettings, ReplaceProjectSettings, SettingsFailure, SettingsRevision,
    },
};
use linex_domain::{
    CorrelationId, ErrorCode, OrganizationId, ProjectId, ProjectSettings, Revision,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
fn convert<T: DeserializeOwned>(value: &impl Serialize) -> Result<T, ()> {
    serde_json::from_value(serde_json::to_value(value).map_err(|_| ())?).map_err(|_| ())
}
fn revision(value: SettingsRevision) -> SettingsRevisionResponse {
    SettingsRevisionResponse {
        id: value.id.to_string(),
        number: value.number.get(),
        revision: value.project_revision.get(),
        grant_generation: value.grant_generation.get(),
        author_user_id: value.author.to_string(),
        created_at: value.created_at.to_string(),
        requested: convert(&value.requested).expect("settings DTO contract"),
        defaults: convert(&value.defaults).expect("defaults DTO contract"),
        effective: convert(&value.effective).expect("effective DTO contract"),
        mappings: value.mappings.map(Into::into),
    }
}
fn current(value: CurrentProjectSettings) -> CurrentSettingsResponse {
    CurrentSettingsResponse {
        revision: value.project_revision.get(),
        head: value.head.map(revision),
        defaults: convert(&value.defaults).expect("defaults DTO contract"),
        initial: convert(&ProjectSettings::default()).expect("settings DTO contract"),
    }
}
fn error(failure: SettingsFailure, id: CorrelationId) -> ApiError {
    match failure {
        SettingsFailure::Project(f) => super::project_management::error(f, id),
        SettingsFailure::Invalid(error) => ApiError::with_validation_field(id, error.field),
        SettingsFailure::Syntax { field } => ApiError::with_validation_field(id, field),
        SettingsFailure::ValidatorUnavailable => ApiError::new(ErrorCode::ServiceUnavailable, id),
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HistoryCursor {
    organization: OrganizationId,
    project: ProjectId,
    administrative: bool,
    number: i64,
}
fn cursor(
    value: Option<String>,
    org: OrganizationId,
    project: ProjectId,
    admin: bool,
    id: CorrelationId,
) -> Result<Option<Revision>, ApiError> {
    let Some(value) = value else { return Ok(None) };
    let invalid = || ApiError::new(ErrorCode::InvalidRequest, id);
    if value.len() > 512 {
        return Err(invalid());
    }
    let decoded: HistoryCursor =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(value).map_err(|_| invalid())?)
            .map_err(|_| invalid())?;
    if decoded.organization != org || decoded.project != project || decoded.administrative != admin
    {
        return Err(invalid());
    }
    Ok(Some(Revision::new(decoded.number).map_err(|_| invalid())?))
}
#[utoipa::path(operation_id="read_project_settings",get,path="/api/v1/organizations/{organization_id}/projects/{project_id}/settings",tag="project-settings",params(("organization_id"=String,Path),("project_id"=String,Path)),responses((status=200,body=CurrentSettingsResponse),(status=403,body=ApiErrorEnvelope),(status=404,body=ApiErrorEnvelope)))]
pub(crate) async fn read(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, project) = scope(path, id)?;
    let value = match mode {
        AccessPath::Owner => {
            state
                .project_settings
                .as_ref()
                .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))?
                .current(grant(&state, &browser, id, org, project).await?)
                .await
        }
        AccessPath::Administrator => {
            state
                .platform_project_settings
                .as_ref()
                .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))?
                .current_as_admin(
                    admin_context(&state, &browser, id, PlatformScope::Organization(org)).await?,
                    parse_reason(&headers).map_err(|e| conditional_error(e, id))?,
                    project,
                )
                .await
        }
    }
    .map_err(|e| error(e, id))?;
    let value = current(value);
    let rev = value.revision;
    Ok(versioned(value, rev, StatusCode::OK))
}
#[utoipa::path(operation_id="replace_project_settings",patch,path="/api/v1/organizations/{organization_id}/projects/{project_id}/settings",tag="project-settings",params(("organization_id"=String,Path),("project_id"=String,Path),("If-Match"=String,Header,description="Required strong project aggregate ETag")),request_body=ReplaceSettingsRequest,responses((status=200,body=SettingsRevisionResponse),(status=400,body=ApiErrorEnvelope),(status=412,body=ApiErrorEnvelope),(status=422,body=ApiErrorEnvelope,headers(("X-Linex-Validation-Field"=String,description="Static invalid settings field identifier, without submitted text"))),(status=428,body=ApiErrorEnvelope)))]
pub(crate) async fn replace(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    body: Result<Json<ReplaceSettingsRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, project) = scope(path, id)?;
    let expected = parse_if_match(&headers).map_err(|e| conditional_error(e, id))?;
    let Json(body) = body.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let command = ReplaceProjectSettings {
        expected_project_revision: expected,
        expected_settings_number: body
            .expected_settings_number
            .map(Revision::new)
            .transpose()
            .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?,
        requested: convert(&body.requested)
            .map_err(|()| ApiError::new(ErrorCode::ValidationFailed, id))?,
    };
    let value = match mode {
        AccessPath::Owner => {
            state
                .project_settings
                .as_ref()
                .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))?
                .replace(grant(&state, &browser, id, org, project).await?, command)
                .await
        }
        AccessPath::Administrator => {
            state
                .platform_project_settings
                .as_ref()
                .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))?
                .replace_as_admin(
                    admin_context(&state, &browser, id, PlatformScope::Organization(org)).await?,
                    parse_reason(&headers).map_err(|e| conditional_error(e, id))?,
                    project,
                    command,
                )
                .await
        }
    }
    .map_err(|e| error(e, id))?;
    let value = revision(value);
    let rev = value.revision;
    Ok(versioned(value, rev, StatusCode::OK))
}
#[utoipa::path(operation_id="project_settings_history",get,path="/api/v1/organizations/{organization_id}/projects/{project_id}/settings/history",tag="project-settings",params(("organization_id"=String,Path),("project_id"=String,Path),SettingsHistoryQuery),responses((status=200,body=SettingsHistoryResponse),(status=400,body=ApiErrorEnvelope)))]
pub(crate) async fn history(
    State(state): State<AuthState>,
    Extension(id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    query: Result<Query<SettingsHistoryQuery>, QueryRejection>,
) -> Result<Json<SettingsHistoryResponse>, ApiError> {
    let (org, project) = scope(path, id)?;
    let Query(query) = query.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let limit = query.limit.unwrap_or(10);
    if !(1..=25).contains(&limit) {
        return Err(ApiError::new(ErrorCode::InvalidRequest, id));
    }
    let admin = matches!(mode, AccessPath::Administrator);
    let before = cursor(query.cursor, org, project, admin, id)?;
    let page = match mode {
        AccessPath::Owner => {
            state
                .project_settings
                .as_ref()
                .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))?
                .history(
                    grant(&state, &browser, id, org, project).await?,
                    before,
                    limit,
                )
                .await
        }
        AccessPath::Administrator => {
            state
                .platform_project_settings
                .as_ref()
                .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))?
                .history_as_admin(
                    admin_context(&state, &browser, id, PlatformScope::Organization(org)).await?,
                    parse_reason(&headers).map_err(|e| conditional_error(e, id))?,
                    project,
                    before,
                    limit,
                )
                .await
        }
    }
    .map_err(|e| error(e, id))?;
    let next_cursor = if page.has_more {
        page.items.last().map(|r| {
            URL_SAFE_NO_PAD.encode(
                serde_json::to_vec(&HistoryCursor {
                    organization: org,
                    project,
                    administrative: admin,
                    number: r.number.get(),
                })
                .expect("cursor contract"),
            )
        })
    } else {
        None
    };
    Ok(Json(SettingsHistoryResponse {
        items: page.items.into_iter().map(revision).collect(),
        next_cursor,
    }))
}

#[cfg(test)]
mod tests {
    use super::dto::{
        EffectiveProjectSettingsDto, ProjectSettingsDto, SettingDto, SettingsDefaultsDto,
    };
    use super::*;
    #[test]
    fn full_document_dto_matches_domain_and_rejects_omission_null_unknowns() {
        let defaults = linex_domain::SettingsDefaults::v1(1, 7200);
        let requested = ProjectSettings::default();
        let (_, effective) = requested.clone().normalize_and_resolve(&defaults).unwrap();
        let dto: ProjectSettingsDto = convert(&requested).unwrap();
        assert_eq!(convert::<ProjectSettings>(&dto).unwrap(), requested);
        assert_eq!(
            convert::<linex_domain::SettingsDefaults>(
                &convert::<SettingsDefaultsDto>(&defaults).unwrap()
            )
            .unwrap(),
            defaults
        );
        assert_eq!(
            convert::<linex_domain::EffectiveProjectSettings>(
                &convert::<EffectiveProjectSettingsDto>(&effective).unwrap()
            )
            .unwrap(),
            effective
        );
        let mut encoded = serde_json::to_value(&requested).unwrap();
        encoded
            .as_object_mut()
            .unwrap()
            .remove("plane_automation_identity");
        let legacy_dto: ProjectSettingsDto = serde_json::from_value(encoded.clone()).unwrap();
        assert_eq!(convert::<ProjectSettings>(&legacy_dto).unwrap(), requested);
        assert_eq!(
            serde_json::from_value::<ProjectSettings>(encoded.clone()).unwrap(),
            requested
        );
        for key in encoded.as_object().unwrap().keys() {
            let mut missing = encoded.clone();
            missing.as_object_mut().unwrap().remove(key);
            assert!(
                serde_json::from_value::<ProjectSettingsDto>(missing.clone()).is_err(),
                "DTO {key}"
            );
            assert!(
                serde_json::from_value::<ProjectSettings>(missing).is_err(),
                "domain {key}"
            );
        }
        assert!(serde_json::from_str::<ReplaceSettingsRequest>(r#"{"requested":{}}"#).is_err());
        assert!(serde_json::from_str::<SettingDto<bool>>("null").is_err());
        assert!(
            serde_json::from_str::<SettingDto<bool>>(r#"{"mode":"inherit","unknown":1}"#).is_err()
        );
        assert!(
            serde_json::from_str::<SettingDto<Option<String>>>(r#"{"mode":"override"}"#).is_err()
        );
        let mut unknown = encoded;
        unknown["plaintext_secret"] = "synthetic-value".into();
        assert!(serde_json::from_value::<ProjectSettingsDto>(unknown).is_err());
    }
    #[test]
    fn history_cursor_is_bound_to_project_tenant_access_plane_and_positive_revision() {
        let org = OrganizationId::generate();
        let project = ProjectId::generate();
        let id = CorrelationId::generate();
        let encode = |org, project, administrative, number| {
            Some(
                URL_SAFE_NO_PAD.encode(
                    serde_json::to_vec(&HistoryCursor {
                        organization: org,
                        project,
                        administrative,
                        number,
                    })
                    .unwrap(),
                ),
            )
        };
        assert_eq!(
            cursor(encode(org, project, false, 2), org, project, false, id)
                .unwrap()
                .unwrap()
                .get(),
            2
        );
        for value in [
            Some("?".into()),
            Some("x".repeat(513)),
            encode(org, project, true, 2),
            encode(OrganizationId::generate(), project, false, 2),
            encode(org, ProjectId::generate(), false, 2),
            encode(org, project, false, 0),
        ] {
            assert!(cursor(value, org, project, false, id).is_err());
        }
    }
}
