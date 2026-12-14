//! Public connection metadata; GitHub numeric identifiers remain exact strings.
use linex_application::git_connections::{
    PermissionLevel,
    state::{GitConnectionRecord, GitOperationRecord, GitRepositoryRecord},
};
use linex_domain::{ConnectionOperationId, ProviderConnectionId, UtcTimestamp};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

#[derive(Serialize, ToSchema)]
pub struct GitConnectionResponse {
    #[schema(value_type=String,format="uuid")]
    pub id: ProviderConnectionId,
    pub installation_id: String,
    pub display_name: String,
    pub account_id: Option<String>,
    pub account_name: Option<String>,
    pub state: String,
    pub revision: i64,
    #[schema(value_type=String,format="date-time")]
    pub created_at: UtcTimestamp,
    #[schema(value_type=Option<String>,format="date-time")]
    pub verified_at: Option<UtcTimestamp>,
}
impl From<GitConnectionRecord> for GitConnectionResponse {
    fn from(r: GitConnectionRecord) -> Self {
        Self {
            id: r.id,
            installation_id: r.installation_id.to_string(),
            display_name: r.display_name,
            account_id: r.account_id.map(|id| id.to_string()),
            account_name: r.account_name,
            state: r.state.as_str().to_owned(),
            revision: r.revision.get(),
            created_at: r.created_at,
            verified_at: r.verified_at,
        }
    }
}
#[derive(Serialize, ToSchema)]
pub struct GitConnectionPageResponse {
    pub items: Vec<GitConnectionResponse>,
    pub next_cursor: Option<String>,
    pub authorization_available: bool,
    pub discovery_available: bool,
}
#[derive(Serialize, ToSchema)]
pub struct GitPermissionResponse {
    pub permission: String,
    pub level: String,
}
#[derive(Serialize, ToSchema)]
pub struct GitRepositoryResponse {
    pub id: String,
    pub display_name: String,
    pub default_branch: Option<String>,
    pub archived: bool,
    pub disabled: bool,
    pub health: String,
    pub missing_permissions: Vec<GitPermissionResponse>,
    #[schema(value_type=Option<String>,format="date-time")]
    pub checked_at: Option<UtcTimestamp>,
    #[schema(value_type=Option<String>,format="date-time")]
    pub invalidated_at: Option<UtcTimestamp>,
}
impl From<GitRepositoryRecord> for GitRepositoryResponse {
    fn from(r: GitRepositoryRecord) -> Self {
        Self {
            id: r.repository.resource.id.as_str().to_owned(),
            display_name: r.repository.display_name.as_str().to_owned(),
            default_branch: r.repository.default_ref.map(|v| v.as_str().to_owned()),
            archived: r.repository.archived,
            disabled: r.repository.disabled,
            health: r.health.as_str().to_owned(),
            missing_permissions: r
                .missing_permissions
                .into_iter()
                .map(|p| GitPermissionResponse {
                    permission: p.permission.as_str().to_owned(),
                    level: match p.level {
                        PermissionLevel::Read => "read",
                        PermissionLevel::Write => "write",
                    }
                    .to_owned(),
                })
                .collect(),
            checked_at: r.checked_at,
            invalidated_at: r.invalidated_at,
        }
    }
}
#[derive(Serialize, ToSchema)]
pub struct GitRepositoryPageResponse {
    pub items: Vec<GitRepositoryResponse>,
    pub next_cursor: Option<String>,
    pub revision: i64,
}
#[derive(Serialize, ToSchema)]
pub struct GitOperationResponse {
    #[schema(value_type=String,format="uuid")]
    pub id: ConnectionOperationId,
    #[schema(value_type=String,format="uuid")]
    pub connection_id: ProviderConnectionId,
    pub repository_id: Option<String>,
    pub kind: String,
    pub state: String,
    pub health: String,
    #[schema(value_type=String,format="date-time")]
    pub created_at: UtcTimestamp,
    #[schema(value_type=Option<String>,format="date-time")]
    pub expires_at: Option<UtcTimestamp>,
    #[schema(value_type=Option<String>,format="date-time")]
    pub finished_at: Option<UtcTimestamp>,
    #[schema(value_type=Option<String>,format="date-time")]
    pub retry_at: Option<UtcTimestamp>,
}
impl From<GitOperationRecord> for GitOperationResponse {
    fn from(r: GitOperationRecord) -> Self {
        Self {
            id: r.id,
            connection_id: r.connection_id,
            kind: if r.repository_id.is_some() {
                "repository_check"
            } else {
                "authorization"
            }
            .to_owned(),
            repository_id: r.repository_id.map(|id| id.to_string()),
            state: r.state.as_str().to_owned(),
            health: r.health.as_str().to_owned(),
            created_at: r.created_at,
            expires_at: r.expires_at,
            finished_at: r.finished_at,
            retry_at: r.retry_at,
        }
    }
}
#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in=Query)]
#[serde(deny_unknown_fields)]
pub struct GitPageQuery {
    pub cursor: Option<String>,
    pub limit: Option<u16>,
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GitCheckRequest {
    pub repository_id: String,
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectGitInstallationRequest {
    pub installation_id: String,
    pub display_name: String,
}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RefreshGitInstallationRequest {}
#[derive(Serialize, ToSchema)]
pub struct GitAuthorizationResponse {
    pub connection: GitConnectionResponse,
    pub operation: GitOperationResponse,
    pub authorization_url: Option<String>,
}
