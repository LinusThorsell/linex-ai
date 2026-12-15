//! Write-only organization secrets and safe project grant projections.
use std::{str::FromStr, sync::Arc};

use axum::{
    Extension, Json, Router,
    extract::{
        DefaultBodyLimit, Path, Query, State,
        rejection::{JsonRejection, PathRejection, QueryRejection},
    },
    http::{HeaderMap, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::{
    Page, ProtocolSecret, SessionFailure, TenancyFailure, ViewSecretMetadata, authorize_project,
    connections::{ConnectionAuthority, CredentialEncryption},
    secrets::{
        CreateGrant, CreateSecret, EncryptedSecretValue, GrantMetadata, ProjectSecretReader,
        SecretChange, SecretMetadata, SecretRepository, SecretValue, VersionMetadata,
        normalize_name,
        oci::{OciCheck, OciCheckRepository, OciFailure, OciRegistryCheck},
    },
};
use linex_domain::{
    CorrelationId, ErrorCode, OrganizationId, ProjectId, Revision, SecretGrantId, SecretId,
    SecretVersionId, UtcTimestamp,
    secrets::{GrantScope, RegistryRepository},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use utoipa::ToSchema;
use zeroize::{Zeroize, Zeroizing};

use crate::auth::AuthState;

use super::{
    browser_session::{AuthenticatedBrowser, BrowserAuthenticationFailure, authenticate_headers},
    codex_credentials::{authority, require_tls},
    conditional::{idempotency, parse_if_match},
    error::{ApiError, ApiErrorEnvelope},
    method_not_allowed,
    organizations::{authenticated, conditional_error, tenancy_error},
    plane_connections::AccessPath,
    project_management::versioned,
    project_settings::dto::EnvironmentStageDto,
};

#[derive(Clone)]
pub struct SecretsApi {
    pub repository: Arc<dyn SecretRepository>,
    pub encryption: Arc<dyn CredentialEncryption>,
    pub oci_checks: Arc<dyn OciCheckRepository>,
    pub registry: Arc<dyn OciRegistryCheck>,
}

pub(super) fn routes() -> Router<AuthState> {
    let mut routes = Router::new();
    for (prefix, mode) in [
        ("", AccessPath::Owner),
        ("/admin", AccessPath::Administrator),
    ] {
        let collection = format!("{prefix}/organizations/{{organization_id}}/secrets");
        let project = format!(
            "{prefix}/organizations/{{organization_id}}/projects/{{project_id}}/secret-grants"
        );
        routes = routes.merge(
            Router::new()
                .route(
                    &collection,
                    get(list)
                        .merge(axum::routing::post(create).layer(middleware::from_fn(require_tls)))
                        .fallback(method_not_allowed),
                )
                .route(
                    &format!("{collection}/{{secret_id}}"),
                    axum::routing::patch(replace)
                        .layer(middleware::from_fn(require_tls))
                        .delete(remove)
                        .fallback(method_not_allowed),
                )
                .route(
                    &format!("{collection}/{{secret_id}}/versions"),
                    get(versions).fallback(method_not_allowed),
                )
                .route(
                    &format!("{collection}/{{secret_id}}/versions/{{version_id}}"),
                    delete(revoke_version).fallback(method_not_allowed),
                )
                .route(
                    &format!("{collection}/{{secret_id}}/versions/{{version_id}}/test"),
                    axum::routing::post(test_registry_credential)
                        .layer(DefaultBodyLimit::max(2048))
                        .layer(middleware::from_fn(require_tls))
                        .fallback(method_not_allowed),
                )
                .route(
                    &project,
                    get(grants).post(grant).fallback(method_not_allowed),
                )
                .route(
                    &format!("{project}/{{grant_id}}"),
                    delete(revoke_grant).fallback(method_not_allowed),
                )
                .layer(DefaultBodyLimit::max(400 * 1024))
                .layer(Extension(mode)),
        );
    }
    routes
}

#[derive(Deserialize)]
#[serde(transparent)]
pub struct SecretText(String);
impl Drop for SecretText {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}
impl SecretText {
    fn take(&mut self) -> ProtocolSecret {
        ProtocolSecret::new(std::mem::take(&mut self.0).into_bytes())
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SecretValueInput {
    OciRegistry {
        #[schema(value_type = String, write_only)]
        username: SecretText,
        #[schema(value_type = String, write_only)]
        password: SecretText,
    },
    AgentEnvironment {
        #[schema(value_type = String, write_only)]
        value: SecretText,
    },
}
impl SecretValueInput {
    fn validate(mut self, id: CorrelationId) -> Result<SecretValue, ApiError> {
        match &mut self {
            Self::OciRegistry { username, password } => {
                SecretValue::registry(&username.take(), &password.take())
            }
            Self::AgentEnvironment { value } => SecretValue::environment(&value.take()),
        }
        .map_err(|error| input_error(error, id, "value"))
    }
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateSecretRequest {
    display_name: String,
    value: SecretValueInput,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SecretGrantScope {
    OciRegistry {
        hostname: String,
        namespace_prefix: String,
    },
    AgentEnvironment {
        #[serde(default)]
        stages: Vec<EnvironmentStageDto>,
    },
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateSecretGrantRequest {
    #[schema(format = "uuid")]
    secret_id: String,
    scope: SecretGrantScope,
}

#[derive(Serialize, ToSchema)]
pub struct OrganizationSecretResponse {
    #[schema(format = "uuid")]
    id: String,
    kind: &'static str,
    display_name: String,
    revision: i64,
    #[schema(format = "uuid")]
    current_version_id: Option<String>,
    #[schema(format = "date-time")]
    created_at: String,
    #[schema(format = "date-time")]
    removed_at: Option<String>,
}

impl From<SecretMetadata> for OrganizationSecretResponse {
    fn from(value: SecretMetadata) -> Self {
        Self {
            id: value.id.to_string(),
            kind: value.kind.as_str(),
            display_name: value.display_name,
            revision: value.revision,
            current_version_id: value.current_version_id.map(|version| version.to_string()),
            created_at: value.created_at.to_string(),
            removed_at: value.removed_at.map(|timestamp| timestamp.to_string()),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct SecretVersionResponse {
    #[schema(format = "uuid")]
    id: String,
    number: i64,
    #[schema(format = "date-time")]
    created_at: String,
    #[schema(format = "date-time")]
    revoked_at: Option<String>,
}
impl From<VersionMetadata> for SecretVersionResponse {
    fn from(value: VersionMetadata) -> Self {
        Self {
            id: value.id.to_string(),
            number: value.number,
            created_at: value.created_at.to_string(),
            revoked_at: value.revoked_at.map(|timestamp| timestamp.to_string()),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct ProjectSecretGrantResponse {
    #[schema(format = "uuid")]
    id: String,
    secret: OrganizationSecretResponse,
    scope: SecretGrantScope,
    #[schema(format = "date-time")]
    created_at: String,
    #[schema(format = "date-time")]
    revoked_at: Option<String>,
}
impl From<GrantMetadata> for ProjectSecretGrantResponse {
    fn from(value: GrantMetadata) -> Self {
        let scope = match value.scope {
            GrantScope::OciRegistry {
                hostname,
                namespace_prefix,
            } => SecretGrantScope::OciRegistry {
                hostname,
                namespace_prefix,
            },
            GrantScope::AgentEnvironment { stages } => SecretGrantScope::AgentEnvironment {
                stages: stages
                    .into_iter()
                    .map(|stage| match stage {
                        linex_domain::project_settings::EnvironmentStage::Bootstrap => {
                            EnvironmentStageDto::Bootstrap
                        }
                        linex_domain::project_settings::EnvironmentStage::Codex => {
                            EnvironmentStageDto::Codex
                        }
                        linex_domain::project_settings::EnvironmentStage::AppStart => {
                            EnvironmentStageDto::AppStart
                        }
                        linex_domain::project_settings::EnvironmentStage::Validation => {
                            EnvironmentStageDto::Validation
                        }
                        linex_domain::project_settings::EnvironmentStage::AppStop => {
                            EnvironmentStageDto::AppStop
                        }
                    })
                    .collect(),
            },
        };
        Self {
            id: value.id.to_string(),
            secret: value.secret.into(),
            scope,
            created_at: value.created_at.to_string(),
            revoked_at: value.revoked_at.map(|timestamp| timestamp.to_string()),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct SecretPage<T> {
    items: Vec<T>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretPageQuery {
    cursor: Option<String>,
    limit: Option<u16>,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
struct CursorScope {
    org: OrganizationId,
    target: Option<CursorTarget>,
    admin: bool,
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum CursorTarget {
    Secret(SecretId),
    Project(ProjectId),
}

impl CursorScope {
    fn new(org: OrganizationId, target: Option<CursorTarget>, mode: AccessPath) -> Self {
        Self {
            org,
            target,
            admin: matches!(mode, AccessPath::Administrator),
        }
    }
}

fn read_page<T: DeserializeOwned>(
    query: Result<Query<SecretPageQuery>, QueryRejection>,
    scope: CursorScope,
    id: CorrelationId,
) -> Result<(Option<T>, u16), ApiError> {
    let bad = || ApiError::new(ErrorCode::InvalidRequest, id);
    let Query(query) = query.map_err(|_| bad())?;
    let limit = query.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) {
        return Err(bad());
    }
    let Some(value) = query.cursor else {
        return Ok((None, limit));
    };
    if value.len() > 512 {
        return Err(bad());
    }
    let (observed, after): (CursorScope, T) =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(value).map_err(|_| bad())?)
            .map_err(|_| bad())?;
    if observed != scope {
        return Err(bad());
    }
    Ok((Some(after), limit))
}

fn response_page<T, R: From<T> + Serialize, P: Serialize>(
    page: Page<T>,
    scope: CursorScope,
    position: fn(&T) -> P,
    id: CorrelationId,
) -> Result<Response, ApiError> {
    let next_cursor = if page.has_more {
        let last = page
            .items
            .last()
            .ok_or_else(|| ApiError::new(ErrorCode::InternalError, id))?;
        let cursor = serde_json::to_vec(&(scope, position(last)))
            .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?;
        Some(URL_SAFE_NO_PAD.encode(cursor))
    } else {
        None
    };
    Ok(Json(SecretPage {
        items: page.items.into_iter().map(R::from).collect(),
        next_cursor,
    })
    .into_response())
}

fn input_error(error: TenancyFailure, id: CorrelationId, field: &'static str) -> ApiError {
    if error == TenancyFailure::InvalidInput {
        ApiError::with_validation_field(id, field)
    } else {
        tenancy_error(error, id)
    }
}

fn api(state: &AuthState, id: CorrelationId) -> Result<&SecretsApi, ApiError> {
    state
        .secrets
        .as_ref()
        .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))
}

fn parse<T: FromStr>(value: &str, id: CorrelationId) -> Result<T, ApiError> {
    value
        .parse()
        .map_err(|_| ApiError::new(ErrorCode::NotFound, id))
}

fn path<T>(path: Result<Path<T>, PathRejection>, id: CorrelationId) -> Result<T, ApiError> {
    path.map(|Path(path)| path)
        .map_err(|_| ApiError::new(ErrorCode::NotFound, id))
}

fn body<T>(body: Result<Json<T>, JsonRejection>, id: CorrelationId) -> Result<T, ApiError> {
    body.map(|Json(body)| body)
        .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))
}

fn secret_response(value: SecretMetadata, status: StatusCode) -> Response {
    let revision = value.revision;
    versioned(OrganizationSecretResponse::from(value), revision, status)
}

#[utoipa::path(get,path="/api/v1/organizations/{organization_id}/secrets",tag="secrets",operation_id="list_organization_secrets",params(("organization_id"=String,Path),("cursor"=Option<String>,Query),("limit"=Option<u16>,Query)),responses((status=200,body=SecretPage<OrganizationSecretResponse>),(status=400,body=ApiErrorEnvelope)))]
pub(crate) async fn list(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    org: Result<Path<String>, PathRejection>,
    query: Result<Query<SecretPageQuery>, QueryRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let org = parse(&path(org, id)?, id)?;
    let access = authority(&state, &browser, org, mode, &headers, id).await?;
    let scope = CursorScope::new(org, None, mode);
    let (after, limit) = read_page(query, scope, id)?;
    let items = api(&state, id)?
        .repository
        .list_secrets(access, after, limit)
        .await
        .map_err(|error| tenancy_error(error, id))?;
    response_page::<_, OrganizationSecretResponse, _>(items, scope, |secret| secret.id, id)
}

#[utoipa::path(post,path="/api/v1/organizations/{organization_id}/secrets",tag="secrets",operation_id="create_organization_secret",params(("organization_id"=String,Path),("Idempotency-Key"=String,Header)),request_body=CreateSecretRequest,responses((status=201,body=OrganizationSecretResponse),(status=422,body=ApiErrorEnvelope)))]
pub(crate) async fn create(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    org: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    request: Result<Json<CreateSecretRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let org = parse(&path(org, id)?, id)?;
    let access = authority(&state, &browser, org, mode, &headers, id).await?;
    let request = body(request, id)?;
    let name = normalize_name(&request.display_name)
        .map_err(|error| input_error(error, id, "display_name"))?;
    let value = request.value.validate(id)?;
    let mut fingerprint = Zeroizing::new(
        serde_json::to_vec(&(org, name, value.kind(), access.audit_reason()))
            .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?,
    );
    fingerprint.push(0);
    fingerprint.extend_from_slice(value.encoded().expose());
    let idempotency = idempotency(&headers, b"secret.create", &fingerprint)
        .map_err(|error| conditional_error(error, id))?;
    let api = api(&state, id)?;
    let encrypted =
        EncryptedSecretValue::seal(api.encryption.as_ref(), org, SecretId::generate(), &value)
            .map_err(|error| tenancy_error(error, id))?;
    drop(fingerprint);
    drop(value);
    let result = api
        .repository
        .create_secret(
            access,
            CreateSecret {
                display_name: name.to_owned(),
                value: encrypted,
                idempotency,
            },
        )
        .await
        .map_err(|error| tenancy_error(error, id))?;
    Ok(secret_response(result, StatusCode::CREATED))
}

#[utoipa::path(patch,path="/api/v1/organizations/{organization_id}/secrets/{secret_id}",tag="secrets",operation_id="replace_organization_secret_value",params(("organization_id"=String,Path),("secret_id"=String,Path),("If-Match"=String,Header)),request_body=SecretValueInput,responses((status=200,body=OrganizationSecretResponse),(status=412,body=ApiErrorEnvelope),(status=422,body=ApiErrorEnvelope)))]
pub(crate) async fn replace(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    resource: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    request: Result<Json<SecretValueInput>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, secret) = path(resource, id)?;
    let (org, secret) = (parse(&org, id)?, parse(&secret, id)?);
    let access = authority(&state, &browser, org, mode, &headers, id).await?;
    let expected = parse_if_match(&headers).map_err(|error| conditional_error(error, id))?;
    let value = body(request, id)?.validate(id)?;
    let api = api(&state, id)?;
    let encrypted = EncryptedSecretValue::seal(api.encryption.as_ref(), org, secret, &value)
        .map_err(|error| tenancy_error(error, id))?;
    drop(value);
    let result = api
        .repository
        .change_secret(access, secret, expected, SecretChange::Replace(encrypted))
        .await
        .map_err(|error| input_error(error, id, "kind"))?;
    Ok(secret_response(result, StatusCode::OK))
}

#[utoipa::path(delete,path="/api/v1/organizations/{organization_id}/secrets/{secret_id}",tag="secrets",operation_id="remove_organization_secret",params(("organization_id"=String,Path),("secret_id"=String,Path),("If-Match"=String,Header)),responses((status=200,body=OrganizationSecretResponse),(status=412,body=ApiErrorEnvelope)))]
pub(crate) async fn remove(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    resource: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, secret) = path(resource, id)?;
    let access = authority(&state, &browser, parse(&org, id)?, mode, &headers, id).await?;
    let expected = parse_if_match(&headers).map_err(|error| conditional_error(error, id))?;
    let result = api(&state, id)?
        .repository
        .change_secret(access, parse(&secret, id)?, expected, SecretChange::Remove)
        .await
        .map_err(|error| tenancy_error(error, id))?;
    Ok(secret_response(result, StatusCode::OK))
}

#[utoipa::path(get,path="/api/v1/organizations/{organization_id}/secrets/{secret_id}/versions",tag="secrets",operation_id="list_organization_secret_versions",params(("organization_id"=String,Path),("secret_id"=String,Path),("cursor"=Option<String>,Query),("limit"=Option<u16>,Query)),responses((status=200,body=SecretPage<SecretVersionResponse>),(status=404,body=ApiErrorEnvelope)))]
pub(crate) async fn versions(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    resource: Result<Path<(String, String)>, PathRejection>,
    query: Result<Query<SecretPageQuery>, QueryRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, secret) = path(resource, id)?;
    let (org, secret): (_, SecretId) = (parse(&org, id)?, parse(&secret, id)?);
    let access = authority(&state, &browser, org, mode, &headers, id).await?;
    let scope = CursorScope::new(org, Some(CursorTarget::Secret(secret)), mode);
    let (after, limit) = read_page::<i64>(query, scope, id)?;
    let after = after
        .map(Revision::new)
        .transpose()
        .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, id))?;
    let items = api(&state, id)?
        .repository
        .list_secret_versions(access, secret, after, limit)
        .await
        .map_err(|error| tenancy_error(error, id))?;
    response_page::<_, SecretVersionResponse, _>(items, scope, |version| version.number, id)
}

#[utoipa::path(delete,path="/api/v1/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}",tag="secrets",operation_id="revoke_organization_secret_version",params(("organization_id"=String,Path),("secret_id"=String,Path),("version_id"=String,Path),("If-Match"=String,Header)),responses((status=200,body=OrganizationSecretResponse),(status=412,body=ApiErrorEnvelope)))]
pub(crate) async fn revoke_version(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    resource: Result<Path<(String, String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, secret, version) = path(resource, id)?;
    let access = authority(&state, &browser, parse(&org, id)?, mode, &headers, id).await?;
    let expected = parse_if_match(&headers).map_err(|error| conditional_error(error, id))?;
    let version = parse::<SecretVersionId>(&version, id)?;
    let result = api(&state, id)?
        .repository
        .change_secret(
            access,
            parse(&secret, id)?,
            expected,
            SecretChange::RevokeVersion(version),
        )
        .await
        .map_err(|error| tenancy_error(error, id))?;
    Ok(secret_response(result, StatusCode::OK))
}

#[utoipa::path(get,path="/api/v1/organizations/{organization_id}/projects/{project_id}/secret-grants",tag="secrets",operation_id="list_project_secret_grants",params(("organization_id"=String,Path),("project_id"=String,Path),("cursor"=Option<String>,Query),("limit"=Option<u16>,Query)),responses((status=200,body=SecretPage<ProjectSecretGrantResponse>),(status=404,body=ApiErrorEnvelope)))]
pub(crate) async fn grants(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    resource: Result<Path<(String, String)>, PathRejection>,
    query: Result<Query<SecretPageQuery>, QueryRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, project) = path(resource, id)?;
    let (org, project): (_, ProjectId) = (parse(&org, id)?, parse(&project, id)?);
    let reader = match mode {
        AccessPath::Owner => {
            let auth = state
                .project_authorization
                .as_deref()
                .ok_or_else(|| ApiError::new(ErrorCode::ServiceUnavailable, id))?;
            let grant =
                authorize_project::<ViewSecretMetadata>(auth, authenticated(&browser, id), project)
                    .await
                    .map_err(|error| tenancy_error(error, id))?;
            if grant.scope().organization_id() != org {
                return Err(ApiError::new(ErrorCode::NotFound, id));
            }
            ProjectSecretReader::Project(grant)
        }
        AccessPath::Administrator => ProjectSecretReader::Administrator(
            authority(&state, &browser, org, mode, &headers, id).await?,
            project,
        ),
    };
    let scope = CursorScope::new(org, Some(CursorTarget::Project(project)), mode);
    let (after, limit) = read_page(query, scope, id)?;
    let items = api(&state, id)?
        .repository
        .list_project_grants(reader, after, limit)
        .await
        .map_err(|error| tenancy_error(error, id))?;
    response_page::<_, ProjectSecretGrantResponse, _>(items, scope, |grant| grant.id, id)
}

#[utoipa::path(post,path="/api/v1/organizations/{organization_id}/projects/{project_id}/secret-grants",tag="secrets",operation_id="create_project_secret_grant",params(("organization_id"=String,Path),("project_id"=String,Path),("Idempotency-Key"=String,Header)),request_body=CreateSecretGrantRequest,responses((status=201,body=ProjectSecretGrantResponse),(status=422,body=ApiErrorEnvelope)))]
pub(crate) async fn grant(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    resource: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    request: Result<Json<CreateSecretGrantRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (org, project) = path(resource, id)?;
    let (org, project) = (parse(&org, id)?, parse(&project, id)?);
    let access = authority(&state, &browser, org, mode, &headers, id).await?;
    let body = body(request, id)?;
    let secret = parse(&body.secret_id, id)?;
    let scope: GrantScope = serde_json::from_value(
        serde_json::to_value(body.scope)
            .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?,
    )
    .map_err(|_| ApiError::with_validation_field(id, "scope"))?;
    let scope = scope
        .normalize()
        .map_err(|_| ApiError::with_validation_field(id, "scope"))?;
    let fingerprint = serde_json::to_vec(&(org, project, secret, &scope, access.audit_reason()))
        .map_err(|_| ApiError::new(ErrorCode::InternalError, id))?;
    let idempotency = idempotency(&headers, b"secret.grant_create", &fingerprint)
        .map_err(|error| conditional_error(error, id))?;
    let result = api(&state, id)?
        .repository
        .create_grant(
            access,
            CreateGrant {
                project,
                secret,
                scope,
                idempotency,
            },
        )
        .await
        .map_err(|error| input_error(error, id, "scope"))?;
    Ok((
        StatusCode::CREATED,
        Json(ProjectSecretGrantResponse::from(result)),
    )
        .into_response())
}

#[utoipa::path(delete,path="/api/v1/organizations/{organization_id}/projects/{project_id}/secret-grants/{grant_id}",tag="secrets",operation_id="revoke_project_secret_grant",params(("organization_id"=String,Path),("project_id"=String,Path),("grant_id"=String,Path),("If-Match"=String,Header)),responses((status=204),(status=412,body=ApiErrorEnvelope)))]
pub(crate) async fn revoke_grant(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    resource: Result<Path<(String, String, String)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let (org, project, grant) = path(resource, id)?;
    let access = authority(&state, &browser, parse(&org, id)?, mode, &headers, id).await?;
    let expected = parse_if_match(&headers).map_err(|error| conditional_error(error, id))?;
    api(&state, id)?
        .repository
        .revoke_grant(
            access,
            parse(&project, id)?,
            parse::<SecretGrantId>(&grant, id)?,
            expected,
        )
        .await
        .map_err(|error| tenancy_error(error, id))?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RegistryCredentialTestRequest {
    #[schema(max_length = 253)]
    hostname: String,
    #[schema(max_length = 255)]
    repository: String,
}

#[derive(Serialize, ToSchema)]
pub struct RegistryCredentialTestResponse {
    #[schema(value_type = String, format = "uuid")]
    version_id: SecretVersionId,
    hostname: String,
    repository: String,
    #[schema(value_type = String, format = DateTime)]
    checked_at: UtcTimestamp,
    health: &'static str,
}

fn recheck_authentication_error(
    error: BrowserAuthenticationFailure,
    id: CorrelationId,
) -> ApiError {
    let code = match error {
        BrowserAuthenticationFailure::Session(SessionFailure::Unavailable) => {
            ErrorCode::ServiceUnavailable
        }
        BrowserAuthenticationFailure::Session(SessionFailure::Internal) => ErrorCode::InternalError,
        _ => ErrorCode::AuthenticationRequired,
    };
    ApiError::new(code, id)
}

#[utoipa::path(
    post,
    path = "/api/v1/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}/test",
    tag = "secrets",
    operation_id = "test_registry_credential",
    params(("organization_id" = String, Path), ("secret_id" = String, Path),
        ("version_id" = String, Path), ("If-Match" = String, Header)),
    request_body = RegistryCredentialTestRequest,
    responses(
        (status = 200, body = RegistryCredentialTestResponse),
        (status = 403, body = ApiErrorEnvelope),
        (status = 412, body = ApiErrorEnvelope),
        (status = 422, body = ApiErrorEnvelope)
    )
)]
pub(crate) async fn test_registry_credential(
    State(state): State<AuthState>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    Extension(id): Extension<CorrelationId>,
    resource: Result<Path<(String, String, String)>, PathRejection>,
    headers: HeaderMap,
    payload: Result<Json<RegistryCredentialTestRequest>, JsonRejection>,
) -> Result<Json<RegistryCredentialTestResponse>, ApiError> {
    let (org, secret, version) = path(resource, id)?;
    let org = parse(&org, id)?;
    let actor = authority(&state, &browser, org, mode, &headers, id).await?;
    let payload = body(payload, id)?;
    let target = RegistryRepository::parse(&payload.hostname, &payload.repository)
        .map_err(|_| ApiError::with_validation_field(id, "registry_scope"))?;
    let request = OciCheck {
        secret: parse(&secret, id)?,
        version: parse(&version, id)?,
        revision: parse_if_match(&headers).map_err(|error| conditional_error(error, id))?,
        target,
    };
    let api = api(&state, id)?;
    let admitted = api
        .oci_checks
        .admit_oci_check(&actor, &request, api.encryption.as_ref())
        .await
        .map_err(|error| input_error(error, id, "version_id"))?;
    let result = api
        .registry
        .check(&request.target, admitted.credential)
        .await;
    let renewed = authenticate_headers(&state, &headers)
        .await
        .map_err(|failure| recheck_authentication_error(failure, id))?;
    if renewed.user_id != actor.actor() {
        return Err(ApiError::new(ErrorCode::AuthenticationRequired, id));
    }
    let current = authority(
        &state,
        &AuthenticatedBrowser(renewed),
        org,
        mode,
        &headers,
        id,
    )
    .await?;
    if let (ConnectionAuthority::Owner(before), ConnectionAuthority::Owner(after)) =
        (&actor, &current)
        && before.membership_id() != after.membership_id()
    {
        return Err(ApiError::new(ErrorCode::Forbidden, id));
    }
    let observation = api
        .oci_checks
        .finish_oci_check(&current, request, admitted.fence, result)
        .await
        .map_err(|error| tenancy_error(error, id))?;
    Ok(Json(RegistryCredentialTestResponse {
        version_id: observation.request.version,
        hostname: observation.request.target.hostname().into(),
        repository: observation.request.target.repository().into(),
        checked_at: observation.checked_at,
        health: observation
            .result
            .map_or_else(OciFailure::as_str, |()| "healthy"),
    }))
}
