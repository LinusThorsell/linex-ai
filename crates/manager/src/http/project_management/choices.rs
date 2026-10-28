//! Project-authorized provider metadata without organization credential access.
use super::*;
use linex_application::projects::{
    ProjectChoiceKind, ProjectChoicePosition, ProjectProviderChoice,
};
#[derive(Clone, Copy, Debug, Deserialize, Serialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProjectChoiceProvider {
    Plane,
    Github,
}
impl From<ProjectChoiceProvider> for ProjectChoiceKind {
    fn from(provider: ProjectChoiceProvider) -> Self {
        match provider {
            ProjectChoiceProvider::Plane => Self::Plane,
            ProjectChoiceProvider::Github => Self::GitHub,
        }
    }
}
#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in=Query)]
#[serde(deny_unknown_fields)]
pub struct ProjectChoicesQuery {
    pub provider: ProjectChoiceProvider,
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u16>,
    #[param(max_length = 512)]
    pub cursor: Option<String>,
}
#[derive(Serialize, ToSchema)]
pub struct ProjectProviderChoiceResponse {
    #[schema(value_type=String,format="uuid")]
    pub connection_id: ProviderConnectionId,
    pub connection_name: String,
    pub external_id: String,
    pub display_name: String,
    #[schema(value_type=Option<String>,format="uuid")]
    pub plane_discovery_id: Option<ConnectionOperationId>,
    pub plane_workspace: Option<String>,
}
impl From<ProjectProviderChoice> for ProjectProviderChoiceResponse {
    fn from(value: ProjectProviderChoice) -> Self {
        Self {
            connection_id: value.connection_id,
            connection_name: value.connection_name,
            external_id: value.external_id,
            display_name: value.display_name,
            plane_discovery_id: value.plane_discovery_id,
            plane_workspace: value.plane_workspace,
        }
    }
}
#[derive(Serialize, ToSchema)]
pub struct ProjectProviderChoicePageResponse {
    pub items: Vec<ProjectProviderChoiceResponse>,
    pub next_cursor: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChoiceCursor {
    v: u8,
    org: OrganizationId,
    project: ProjectId,
    actor: UserId,
    admin: bool,
    provider: ProjectChoiceProvider,
    connection: ProviderConnectionId,
    external: String,
}

#[utoipa::path(operation_id="list_project_provider_choices",get,path="/api/v1/organizations/{organization_id}/projects/{project_id}/provider-choices",tag="projects",params(("organization_id"=String,Path),("project_id"=String,Path),ProjectChoicesQuery),responses((status=200,body=ProjectProviderChoicePageResponse),(status=400,body=ApiErrorEnvelope)))]
pub(crate) async fn list(
    State(state): State<AuthState>,
    Extension(request_id): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    Extension(mode): Extension<AccessPath>,
    path: Result<Path<(String, String)>, PathRejection>,
    headers: HeaderMap,
    query: Result<Query<ProjectChoicesQuery>, QueryRejection>,
) -> Result<Json<ProjectProviderChoicePageResponse>, ApiError> {
    let (org, project) = scope(path, request_id)?;
    let Query(query) = query.map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
    let actor = authenticated(&browser, request_id).user_id();
    let admin = matches!(mode, AccessPath::Administrator);
    let limit = query.limit.unwrap_or(25);
    if !(1..=100).contains(&limit) {
        return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
    }
    let after = query
        .cursor
        .map(|encoded| {
            if encoded.len() > 512 {
                return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
            }
            let bytes = URL_SAFE_NO_PAD
                .decode(&encoded)
                .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
            if URL_SAFE_NO_PAD.encode(&bytes) != encoded {
                return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
            }
            let cursor: ChoiceCursor = serde_json::from_slice(&bytes)
                .map_err(|_| ApiError::new(ErrorCode::InvalidRequest, request_id))?;
            if cursor.v != 1
                || cursor.org != org
                || cursor.project != project
                || cursor.actor != actor
                || cursor.admin != admin
                || cursor.provider != query.provider
            {
                return Err(ApiError::new(ErrorCode::InvalidRequest, request_id));
            }
            Ok(ProjectChoicePosition {
                connection_id: cursor.connection,
                external_id: cursor.external,
            })
        })
        .transpose()?;
    let value = match mode {
        AccessPath::Owner => {
            repository(&state, request_id)?
                .choices(
                    grant(&state, &browser, request_id, org, project).await?,
                    query.provider.into(),
                    after,
                    limit,
                )
                .await
        }
        AccessPath::Administrator => {
            platform_repository(&state, request_id)?
                .choices_as_admin(
                    admin_context(
                        &state,
                        &browser,
                        request_id,
                        PlatformScope::Organization(org),
                    )
                    .await?,
                    parse_reason(&headers).map_err(|e| conditional_error(e, request_id))?,
                    project,
                    query.provider.into(),
                    after,
                    limit,
                )
                .await
        }
    }
    .map_err(|e| error(e, request_id))?;
    let next_cursor = if value.has_more {
        value
            .items
            .last()
            .map(|last| {
                serde_json::to_vec(&ChoiceCursor {
                    v: 1,
                    org,
                    project,
                    actor,
                    admin,
                    provider: query.provider,
                    connection: last.connection_id,
                    external: last.external_id.clone(),
                })
                .map(|bytes| URL_SAFE_NO_PAD.encode(bytes))
            })
            .transpose()
            .map_err(|_| ApiError::new(ErrorCode::InternalError, request_id))?
    } else {
        None
    };
    Ok(Json(ProjectProviderChoicePageResponse {
        items: value.items.into_iter().map(Into::into).collect(),
        next_cursor,
    }))
}
