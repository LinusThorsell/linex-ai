use linex_application::{
    ports::providers::TicketStateGroup,
    project_setup::{plane::PlaneSetupResult, service::SetupOperation},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StartProjectSetupRequest {}
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReplaceProjectWebhookRequest {
    #[schema(min_length = 1, max_length = 4096, write_only = true)]
    pub secret: String,
}
impl Drop for ReplaceProjectWebhookRequest {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.secret.zeroize();
    }
}
#[derive(Serialize, ToSchema)]
pub struct WebhookSetupResponse {
    #[schema(minimum = 1)]
    pub revision: i64,
    #[schema(max_length = 4096)]
    pub callback_url: Option<String>,
    #[schema(minimum = 1)]
    pub secret_number: Option<i64>,
    pub replaced_at: Option<String>,
    pub last_authenticated_at: Option<String>,
    /// Always false until M4.2 implements durable ingestion.
    pub ingestion_available: bool,
}
#[derive(Serialize, ToSchema)]
pub struct ProjectSetupOperationResponse {
    #[schema(format = "uuid", max_length = 36)]
    pub id: String,
    #[schema(minimum = 1)]
    pub number: i64,
    #[schema(max_length = 16)]
    pub state: String,
    pub created_at: String,
    pub finished_at: Option<String>,
    pub retry_at: Option<String>,
    #[schema(max_length = 32)]
    pub error_code: Option<String>,
}
impl From<SetupOperation> for ProjectSetupOperationResponse {
    fn from(v: SetupOperation) -> Self {
        Self {
            id: v.id.to_string(),
            number: v.number.get(),
            state: v.state.as_str().into(),
            created_at: v.created_at.to_string(),
            finished_at: v.finished_at.map(|t| t.to_string()),
            retry_at: v.retry_at.map(|t| t.to_string()),
            error_code: v.error.map(|e| e.as_str().into()),
        }
    }
}
#[derive(Serialize, ToSchema)]
pub struct SetupLabelResponse {
    #[schema(max_length = 255)]
    pub name: String,
    #[schema(max_items = 2000)]
    pub observed_ids: Vec<String>,
}
#[derive(Serialize, ToSchema)]
pub struct SetupStateResponse {
    #[schema(max_length = 256)]
    pub id: String,
    #[schema(max_length = 255)]
    pub name: String,
    #[schema(max_length = 10)]
    pub group: String,
}
#[derive(Serialize, ToSchema)]
pub struct PlaneSetupResponse {
    #[schema(max_items = 6)]
    pub labels: Vec<SetupLabelResponse>,
    #[schema(max_items = 2000)]
    pub states: Vec<SetupStateResponse>,
    pub in_progress_valid: bool,
    pub done_valid: bool,
    #[schema(max_items = 6)]
    pub manual_labels: Vec<String>,
    #[schema(max_items = 6)]
    pub uncertain_labels: Vec<String>,
}
impl From<PlaneSetupResult> for PlaneSetupResponse {
    fn from(v: PlaneSetupResult) -> Self {
        Self {
            labels: v
                .validation
                .labels
                .into_iter()
                .map(|r| SetupLabelResponse {
                    name: r.name.as_str().into(),
                    observed_ids: r
                        .observed_ids
                        .into_iter()
                        .map(|id| id.as_str().into())
                        .collect(),
                })
                .collect(),
            states: v
                .states
                .into_iter()
                .map(|s| SetupStateResponse {
                    id: s.resource.id.as_str().into(),
                    name: s.name.as_str().into(),
                    group: match s.group {
                        TicketStateGroup::Backlog => "backlog",
                        TicketStateGroup::Unstarted => "unstarted",
                        TicketStateGroup::Started => "started",
                        TicketStateGroup::Completed => "completed",
                        TicketStateGroup::Canceled => "canceled",
                    }
                    .into(),
                })
                .collect(),
            in_progress_valid: v.validation.in_progress_valid,
            done_valid: v.validation.done_valid,
            manual_labels: v.manual_labels.iter().map(|n| n.as_str().into()).collect(),
            uncertain_labels: v
                .uncertain_labels
                .iter()
                .map(|n| n.as_str().into())
                .collect(),
        }
    }
}
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClassicSignaturePolicy {
    Unknown,
}
#[derive(Serialize, ToSchema)]
pub struct GithubSetupResponse {
    #[schema(max_length = 255)]
    pub reference: String,
    #[schema(
        min_length = 40,
        max_length = 64,
        pattern = "^(?:[0-9a-f]{40}|[0-9a-f]{64})$"
    )]
    pub commit: String,
    pub archived: bool,
    pub disabled: bool,
    #[schema(max_items = 8)]
    pub missing_permissions: Vec<String>,
    pub ruleset_signatures_required: bool,
    /// Classic branch protection remains unknown and must be verified before execution.
    pub classic_signature_policy: ClassicSignaturePolicy,
}
impl From<linex_application::project_setup::git::GitSetupResult> for GithubSetupResponse {
    fn from(v: linex_application::project_setup::git::GitSetupResult) -> Self {
        Self {
            reference: v.reference.as_str().into(),
            commit: v.commit.as_str().into(),
            archived: v.archived,
            disabled: v.disabled,
            missing_permissions: v
                .missing_permissions
                .into_iter()
                .map(|p| p.permission.as_str().into())
                .collect(),
            ruleset_signatures_required: v.ruleset_signatures_required,
            classic_signature_policy: ClassicSignaturePolicy::Unknown,
        }
    }
}
#[derive(Serialize, ToSchema)]
pub struct ProjectSetupResponse {
    pub github: Option<GithubSetupResponse>,
    pub github_error: Option<String>,
    pub webhook: WebhookSetupResponse,
    pub latest_operation: Option<ProjectSetupOperationResponse>,
    pub observed_at: Option<String>,
    pub observation_current: bool,
    pub plane: Option<PlaneSetupResponse>,
}
