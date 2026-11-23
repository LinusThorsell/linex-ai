//! Explicit transport DTOs for project configuration. Keep domain independent of `OpenAPI`.
use serde::{Deserialize, Serialize};

/// Absence is represented explicitly. An empty override remains an override.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, utoipa::ToSchema)]
#[serde(
    tag = "mode",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum SettingDto<T> {
    #[default]
    Inherit,
    Override(T),
}
impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for SettingDto<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(
            tag = "mode",
            rename_all = "snake_case",
            deny_unknown_fields,
            bound(deserialize = "T: serde::Deserialize<'de>")
        )]
        enum Wire<T> {
            Inherit {},
            Override {
                #[serde(deserialize_with = "required_setting_value")]
                value: T,
            },
        }
        Ok(match Wire::deserialize(deserializer)? {
            Wire::Inherit {} => Self::Inherit,
            Wire::Override { value } => Self::Override(value),
        })
    }
}
fn required_setting_value<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    T::deserialize(deserializer)
}

macro_rules! string_enum {
    ($name:ident { $($variant:ident),+ }) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
    };
}
string_enum!(MergeMethodDto {
    Squash,
    Merge,
    Rebase
});
string_enum!(WorkflowPolicyDto { Reject, Allow });
string_enum!(EvidencePolicyDto {
    Auto,
    Required,
    Disabled
});
#[derive(
    Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentStageDto {
    Bootstrap,
    Codex,
    AppStart,
    Validation,
    AppStop,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MachineSelectionDto {
    pub server_type: String,
    pub location: String,
    pub image: String,
    pub architecture: String,
}
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ScriptSettingDto {
    pub body: String,
    pub timeout_seconds: SettingDto<u32>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EffectiveScriptDto {
    pub body: String,
    pub timeout_seconds: u32,
}
/// Reference metadata only. M5 must independently authorize and verify it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SecretReferenceDto {
    pub grant_id: String,
    pub version_id: String,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub environment_name: Option<String>,
    pub stages: Vec<EnvironmentStageDto>,
}

/// Replacement settings with an optional Plane automation account.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectSettingsDto {
    pub trigger_label: SettingDto<String>,
    #[serde(default)]
    pub plane_automation_identity: Option<String>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub in_progress_state: Option<String>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub done_state: Option<String>,
    pub target_branch: SettingDto<Option<String>>,
    pub workflow_files: SettingDto<WorkflowPolicyDto>,
    pub merge_method: SettingDto<MergeMethodDto>,
    pub delete_merged_branch: SettingDto<bool>,
    pub public_recursive_submodules: SettingDto<bool>,
    pub machine: SettingDto<Option<MachineSelectionDto>>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub codex_model: Option<String>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub reasoning_effort: Option<String>,
    pub agent_instructions: SettingDto<String>,
    pub bootstrap: ScriptSettingDto,
    pub app_start: ScriptSettingDto,
    pub validation: ScriptSettingDto,
    pub app_stop: ScriptSettingDto,
    pub evidence_policy: SettingDto<EvidencePolicyDto>,
    pub retention_days: SettingDto<u16>,
    pub concurrency: SettingDto<u16>,
    pub secrets: Vec<SecretReferenceDto>,
}

/// Versioned resolution inputs are stored with each revision. Unavailable
/// organization machine/repository defaults remain unknown, never fabricated.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SettingsDefaultsDto {
    pub format_version: u16,
    pub trigger_label: String,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub target_branch: Option<String>,
    pub workflow_files: WorkflowPolicyDto,
    pub merge_method: MergeMethodDto,
    pub delete_merged_branch: bool,
    pub public_recursive_submodules: bool,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub machine: Option<MachineSelectionDto>,
    pub agent_instructions: String,
    pub script_timeouts: [u32; 4],
    pub timeout_min_seconds: u32,
    pub timeout_max_seconds: u32,
    pub evidence_policy: EvidencePolicyDto,
    pub retention_days: u16,
    pub concurrency: u16,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EffectiveProjectSettingsDto {
    pub trigger_label: String,
    #[serde(default)]
    pub plane_automation_identity: Option<String>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub in_progress_state: Option<String>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub done_state: Option<String>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub target_branch: Option<String>,
    pub workflow_files: WorkflowPolicyDto,
    pub merge_method: MergeMethodDto,
    pub delete_merged_branch: bool,
    pub public_recursive_submodules: bool,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub machine: Option<MachineSelectionDto>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub codex_model: Option<String>,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub reasoning_effort: Option<String>,
    pub agent_instructions: String,
    pub bootstrap: EffectiveScriptDto,
    pub app_start: EffectiveScriptDto,
    pub validation: EffectiveScriptDto,
    pub app_stop: EffectiveScriptDto,
    pub evidence_policy: EvidencePolicyDto,
    pub retention_days: u16,
    pub concurrency: u16,
    pub secrets: Vec<SecretReferenceDto>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct SettingsRevisionResponse {
    pub id: String,
    pub number: i64,
    /// Project aggregate revision when the settings were appended.
    pub revision: i64,
    pub grant_generation: i64,
    pub author_user_id: String,
    pub created_at: String,
    pub requested: ProjectSettingsDto,
    pub defaults: SettingsDefaultsDto,
    pub effective: EffectiveProjectSettingsDto,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub mappings: Option<super::super::project_management::ProjectMappingsDto>,
}
#[derive(Serialize, utoipa::ToSchema)]
pub struct CurrentSettingsResponse {
    /// Current project aggregate revision; also the `ETag` for conditional save.
    pub revision: i64,
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub head: Option<SettingsRevisionResponse>,
    pub defaults: SettingsDefaultsDto,
    pub initial: ProjectSettingsDto,
}
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReplaceSettingsRequest {
    #[serde(deserialize_with = "required_option")]
    #[schema(required = true)]
    pub expected_settings_number: Option<i64>,
    pub requested: ProjectSettingsDto,
}
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct SettingsHistoryQuery {
    #[param(max_length = 512)]
    pub cursor: Option<String>,
    #[param(minimum = 1, maximum = 25, default = 10)]
    pub limit: Option<u16>,
}
#[derive(Serialize, utoipa::ToSchema)]
pub struct SettingsHistoryResponse {
    pub items: Vec<SettingsRevisionResponse>,
    pub next_cursor: Option<String>,
}

fn required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}
