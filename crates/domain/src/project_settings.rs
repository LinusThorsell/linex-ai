//! Immutable project configuration values and deterministic resolution.
use serde::{Deserialize, Serialize};

/// Absence is represented explicitly. An empty override remains an override.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(
    tag = "mode",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Setting<T> {
    #[default]
    Inherit,
    Override(T),
}
impl<'de, T: serde::Deserialize<'de>> serde::Deserialize<'de> for Setting<T> {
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

impl<T: Clone> Setting<T> {
    #[must_use]
    pub fn resolve(&self, inherited: &T) -> T {
        match self {
            Self::Inherit => inherited.clone(),
            Self::Override(value) => value.clone(),
        }
    }
}

macro_rules! string_enum {
    ($name:ident { $($variant:ident),+ }) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
    };
}
string_enum!(MergeMethod {
    Squash,
    Merge,
    Rebase
});
string_enum!(WorkflowPolicy { Reject, Allow });
string_enum!(EvidencePolicy {
    Auto,
    Required,
    Disabled
});
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentStage {
    Bootstrap,
    Codex,
    AppStart,
    Validation,
    AppStop,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineSelection {
    pub server_type: String,
    pub location: String,
    pub image: String,
    pub architecture: String,
}
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptSetting {
    pub body: String,
    pub timeout_seconds: Setting<u32>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveScript {
    pub body: String,
    pub timeout_seconds: u32,
}
/// Conservative POSIX names shared by settings validation and stage delivery.
#[must_use]
pub fn valid_environment_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.bytes().enumerate().all(|(index, byte)| {
            byte == b'_' || byte.is_ascii_alphabetic() || (index > 0 && byte.is_ascii_digit())
        })
}

/// Reference metadata only. Current grant authority is checked independently.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretReference {
    pub grant_id: crate::SecretGrantId,
    pub version_id: crate::SecretVersionId,
    #[serde(deserialize_with = "required_option")]
    pub environment_name: Option<String>,
    #[serde(default)]
    pub stages: Vec<EnvironmentStage>,
}

/// Replacement settings. An absent automation identity also covers revisions
/// created before automation assignment was supported.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSettings {
    pub trigger_label: Setting<String>,
    #[serde(default)]
    pub plane_automation_identity: Option<String>,
    #[serde(deserialize_with = "required_option")]
    pub in_progress_state: Option<String>,
    #[serde(deserialize_with = "required_option")]
    pub done_state: Option<String>,
    pub target_branch: Setting<Option<String>>,
    pub workflow_files: Setting<WorkflowPolicy>,
    pub merge_method: Setting<MergeMethod>,
    pub delete_merged_branch: Setting<bool>,
    pub public_recursive_submodules: Setting<bool>,
    pub machine: Setting<Option<MachineSelection>>,
    #[serde(deserialize_with = "required_option")]
    pub codex_model: Option<String>,
    #[serde(deserialize_with = "required_option")]
    pub reasoning_effort: Option<String>,
    pub agent_instructions: Setting<String>,
    pub bootstrap: ScriptSetting,
    pub app_start: ScriptSetting,
    pub validation: ScriptSetting,
    pub app_stop: ScriptSetting,
    pub evidence_policy: Setting<EvidencePolicy>,
    pub retention_days: Setting<u16>,
    pub concurrency: Setting<u16>,
    pub secrets: Vec<SecretReference>,
}

/// Versioned resolution inputs are stored with each revision. Unavailable
/// organization machine/repository defaults remain unknown, never fabricated.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsDefaults {
    pub format_version: u16,
    pub trigger_label: String,
    #[serde(deserialize_with = "required_option")]
    pub target_branch: Option<String>,
    pub workflow_files: WorkflowPolicy,
    pub merge_method: MergeMethod,
    pub delete_merged_branch: bool,
    pub public_recursive_submodules: bool,
    #[serde(deserialize_with = "required_option")]
    pub machine: Option<MachineSelection>,
    pub agent_instructions: String,
    pub script_timeouts: [u32; 4],
    pub timeout_min_seconds: u32,
    pub timeout_max_seconds: u32,
    pub evidence_policy: EvidencePolicy,
    pub retention_days: u16,
    pub concurrency: u16,
}
impl SettingsDefaults {
    /// Deployment bounds are supplied by trusted platform configuration.
    #[must_use]
    pub fn v1(timeout_min_seconds: u32, timeout_max_seconds: u32) -> Self {
        Self {
            format_version: 1,
            trigger_label: "linex".into(),
            target_branch: None,
            workflow_files: WorkflowPolicy::Reject,
            merge_method: MergeMethod::Squash,
            delete_merged_branch: true,
            public_recursive_submodules: false,
            machine: None,
            agent_instructions: String::new(),
            script_timeouts: [1_200, 600, 1_800, 300],
            timeout_min_seconds,
            timeout_max_seconds,
            evidence_policy: EvidencePolicy::Auto,
            retention_days: 30,
            concurrency: 1,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectiveProjectSettings {
    pub trigger_label: String,
    #[serde(default)]
    pub plane_automation_identity: Option<String>,
    #[serde(deserialize_with = "required_option")]
    pub in_progress_state: Option<String>,
    #[serde(deserialize_with = "required_option")]
    pub done_state: Option<String>,
    #[serde(deserialize_with = "required_option")]
    pub target_branch: Option<String>,
    pub workflow_files: WorkflowPolicy,
    pub merge_method: MergeMethod,
    pub delete_merged_branch: bool,
    pub public_recursive_submodules: bool,
    #[serde(deserialize_with = "required_option")]
    pub machine: Option<MachineSelection>,
    #[serde(deserialize_with = "required_option")]
    pub codex_model: Option<String>,
    #[serde(deserialize_with = "required_option")]
    pub reasoning_effort: Option<String>,
    pub agent_instructions: String,
    pub bootstrap: EffectiveScript,
    pub app_start: EffectiveScript,
    pub validation: EffectiveScript,
    pub app_stop: EffectiveScript,
    pub evidence_policy: EvidencePolicy,
    pub retention_days: u16,
    pub concurrency: u16,
    pub secrets: Vec<SecretReference>,
}

/// Safe field identifiers only; never includes submitted text or diagnostics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SettingsValidationError {
    pub field: &'static str,
}
fn invalid(field: &'static str) -> SettingsValidationError {
    SettingsValidationError { field }
}
fn identifier(
    value: &mut String,
    field: &'static str,
    max: usize,
) -> Result<(), SettingsValidationError> {
    *value = value.trim().to_owned();
    if value.is_empty() || value.len() > max || value.chars().any(char::is_control) {
        return Err(invalid(field));
    }
    Ok(())
}
fn optional_identifier(
    value: &mut Option<String>,
    field: &'static str,
    max: usize,
) -> Result<(), SettingsValidationError> {
    if let Some(text) = value {
        identifier(text, field, max)?;
    }
    Ok(())
}
fn normalize_text(
    value: &mut String,
    field: &'static str,
    max: usize,
) -> Result<(), SettingsValidationError> {
    *value = value.replace("\r\n", "\n");
    if value.len() > max || value.contains('\0') {
        return Err(invalid(field));
    }
    Ok(())
}
impl ProjectSettings {
    /// Normalize requested values, resolve against immutable defaults, and
    /// validate all effective bounds. Bash grammar is checked through an
    /// application port before persistence, without running scripts.
    /// # Errors
    /// Returns only a safe field identifier on invalid configuration.
    #[allow(clippy::too_many_lines)]
    pub fn normalize_and_resolve(
        mut self,
        defaults: &SettingsDefaults,
    ) -> Result<(Self, EffectiveProjectSettings), SettingsValidationError> {
        if defaults.format_version != 1
            || defaults.timeout_min_seconds == 0
            || defaults.timeout_min_seconds > defaults.timeout_max_seconds
        {
            return Err(invalid("platform_bounds"));
        }
        if let Setting::Override(value) = &mut self.trigger_label {
            identifier(value, "trigger_label", 255)?;
        }
        if let Some(value) = &mut self.plane_automation_identity {
            let id = uuid::Uuid::parse_str(value.trim())
                .map_err(|_| invalid("plane_automation_identity"))?;
            *value = id.hyphenated().to_string();
        }
        optional_identifier(&mut self.in_progress_state, "in_progress_state", 255)?;
        optional_identifier(&mut self.done_state, "done_state", 255)?;
        if let Setting::Override(value) = &mut self.target_branch {
            optional_identifier(value, "target_branch", 256)?;
        }
        optional_identifier(&mut self.codex_model, "codex_model", 128)?;
        optional_identifier(&mut self.reasoning_effort, "reasoning_effort", 64)?;
        for (field, value) in [
            ("codex_model", &self.codex_model),
            ("reasoning_effort", &self.reasoning_effort),
        ] {
            if value.as_ref().is_some_and(|v| {
                !v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.:/".contains(&b))
            }) {
                return Err(invalid(field));
            }
        }
        if let Setting::Override(text) = &mut self.agent_instructions {
            normalize_text(text, "agent_instructions", 32 * 1024)?;
        }
        if let Setting::Override(Some(machine)) = &mut self.machine {
            for value in [
                &mut machine.server_type,
                &mut machine.location,
                &mut machine.image,
                &mut machine.architecture,
            ] {
                identifier(value, "machine", 255)?;
            }
        }
        let mut scripts = Vec::with_capacity(4);
        for (index, (field, script)) in [
            ("bootstrap", &mut self.bootstrap),
            ("app_start", &mut self.app_start),
            ("validation", &mut self.validation),
            ("app_stop", &mut self.app_stop),
        ]
        .into_iter()
        .enumerate()
        {
            normalize_text(&mut script.body, field, 64 * 1024)?;
            let timeout = script
                .timeout_seconds
                .resolve(&defaults.script_timeouts[index]);
            if !(defaults.timeout_min_seconds..=defaults.timeout_max_seconds).contains(&timeout) {
                return Err(invalid(field));
            }
            scripts.push(EffectiveScript {
                body: script.body.clone(),
                timeout_seconds: timeout,
            });
        }
        if self.secrets.len() > 100 {
            return Err(invalid("secrets"));
        }
        for reference in &mut self.secrets {
            reference.stages.sort_unstable();
            reference.stages.dedup();
            if let Some(name) = &reference.environment_name {
                if !valid_environment_name(name) {
                    return Err(invalid("secrets"));
                }
            } else if !reference.stages.is_empty() {
                return Err(invalid("secrets"));
            }
        }
        self.secrets.sort_by(|a, b| {
            (a.grant_id, a.version_id, &a.environment_name, &a.stages).cmp(&(
                b.grant_id,
                b.version_id,
                &b.environment_name,
                &b.stages,
            ))
        });
        for (index, reference) in self.secrets.iter().enumerate() {
            if self.secrets[..index].iter().any(|other| {
                other == reference
                    || (reference.environment_name.is_none()
                        && other.environment_name.is_none()
                        && reference.grant_id == other.grant_id)
                    || (reference.environment_name.is_some()
                        && other.environment_name == reference.environment_name
                        && reference
                            .stages
                            .iter()
                            .any(|stage| other.stages.contains(stage)))
            }) {
                return Err(invalid("secrets"));
            }
        }
        let effective = EffectiveProjectSettings {
            trigger_label: self.trigger_label.resolve(&defaults.trigger_label),
            plane_automation_identity: self.plane_automation_identity.clone(),
            in_progress_state: self.in_progress_state.clone(),
            done_state: self.done_state.clone(),
            target_branch: self.target_branch.resolve(&defaults.target_branch),
            workflow_files: self.workflow_files.resolve(&defaults.workflow_files),
            merge_method: self.merge_method.resolve(&defaults.merge_method),
            delete_merged_branch: self
                .delete_merged_branch
                .resolve(&defaults.delete_merged_branch),
            public_recursive_submodules: self
                .public_recursive_submodules
                .resolve(&defaults.public_recursive_submodules),
            machine: self.machine.resolve(&defaults.machine),
            codex_model: self.codex_model.clone(),
            reasoning_effort: self.reasoning_effort.clone(),
            agent_instructions: self
                .agent_instructions
                .resolve(&defaults.agent_instructions),
            bootstrap: scripts.remove(0),
            app_start: scripts.remove(0),
            validation: scripts.remove(0),
            app_stop: scripts.remove(0),
            evidence_policy: self.evidence_policy.resolve(&defaults.evidence_policy),
            retention_days: self.retention_days.resolve(&defaults.retention_days),
            concurrency: self.concurrency.resolve(&defaults.concurrency),
            secrets: self.secrets.clone(),
        };
        if !(1..=90).contains(&effective.retention_days) {
            return Err(invalid("retention_days"));
        }
        if !(1..=5).contains(&effective.concurrency) {
            return Err(invalid("concurrency"));
        }
        if effective.agent_instructions.len() > 32 * 1024 {
            return Err(invalid("agent_instructions"));
        }
        if let Some(branch) = &effective.target_branch
            && !valid_branch(branch)
        {
            return Err(invalid("target_branch"));
        }
        Ok((self, effective))
    }
}
#[allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "Git ref components reject the exact case-sensitive .lock suffix"
)]
fn valid_branch(branch: &str) -> bool {
    !branch.is_empty()
        && branch.len() <= 256
        && !branch.starts_with('-')
        && !branch.starts_with('/')
        && !branch.ends_with('/')
        && !branch.ends_with('.')
        && !branch.contains("..")
        && !branch.contains("@{")
        && branch != "HEAD"
        && !branch
            .bytes()
            .any(|b| b <= b' ' || b == 127 || b"~^:?*[\\".contains(&b))
        && branch
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

fn required_option<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn defaults() -> SettingsDefaults {
        SettingsDefaults::v1(1, 7_200)
    }
    #[test]
    fn specified_defaults_and_explicit_overrides_are_reproducible() {
        let (requested, effective) = ProjectSettings::default()
            .normalize_and_resolve(&defaults())
            .unwrap();
        assert_eq!(effective.merge_method, MergeMethod::Squash);
        assert!(effective.delete_merged_branch);
        assert!(!effective.public_recursive_submodules);
        assert_eq!(effective.evidence_policy, EvidencePolicy::Auto);
        assert_eq!((effective.retention_days, effective.concurrency), (30, 1));
        assert_eq!(
            [
                effective.bootstrap.timeout_seconds,
                effective.app_start.timeout_seconds,
                effective.validation.timeout_seconds,
                effective.app_stop.timeout_seconds
            ],
            [1200, 600, 1800, 300]
        );
        assert_eq!(requested.trigger_label, Setting::Inherit);
        let json = serde_json::to_string(&requested).unwrap();
        assert_eq!(
            serde_json::from_str::<ProjectSettings>(&json).unwrap(),
            requested
        );
        let saved_defaults = defaults();
        let mut changed = defaults();
        changed.retention_days = 9;
        assert_eq!(
            requested
                .clone()
                .normalize_and_resolve(&saved_defaults)
                .unwrap()
                .1,
            effective
        );
        assert_eq!(
            requested
                .clone()
                .normalize_and_resolve(&changed)
                .unwrap()
                .1
                .retention_days,
            9
        );
        let mut override_settings = requested;
        override_settings.retention_days = Setting::Override(30);
        override_settings.agent_instructions = Setting::Override(String::new());
        assert_eq!(
            override_settings
                .normalize_and_resolve(&changed)
                .unwrap()
                .1
                .retention_days,
            30
        );
    }
    #[test]
    fn bounds_cover_multibyte_text_and_every_stage() {
        for days in [0, 1, 90, 91] {
            let s = ProjectSettings {
                retention_days: Setting::Override(days),
                ..Default::default()
            };
            assert_eq!(
                s.normalize_and_resolve(&defaults()).is_ok(),
                (1..=90).contains(&days)
            );
        }
        for count in [0, 1, 5, 6] {
            let s = ProjectSettings {
                concurrency: Setting::Override(count),
                ..Default::default()
            };
            assert_eq!(
                s.normalize_and_resolve(&defaults()).is_ok(),
                (1..=5).contains(&count)
            );
        }
        for bytes in [32766, 32768, 32770] {
            let s = ProjectSettings {
                agent_instructions: Setting::Override("é".repeat(bytes / 2)),
                ..Default::default()
            };
            assert_eq!(s.normalize_and_resolve(&defaults()).is_ok(), bytes <= 32768);
        }
        for stage in 0..4 {
            for timeout in [0, 1, 7200, 7201] {
                let mut s = ProjectSettings::default();
                [
                    &mut s.bootstrap,
                    &mut s.app_start,
                    &mut s.validation,
                    &mut s.app_stop,
                ][stage]
                    .timeout_seconds = Setting::Override(timeout);
                assert_eq!(
                    s.normalize_and_resolve(&defaults()).is_ok(),
                    (1..=7200).contains(&timeout)
                );
            }
        }
    }
    #[test]
    fn replacement_omission_null_and_unknown_fields_fail_without_erasing_overrides() {
        for json in [
            "{}",
            "null",
            r#"{"mode":"inherit","value":false}"#,
            r#"{"mode":"override"}"#,
        ] {
            assert!(serde_json::from_str::<ProjectSettings>(json).is_err());
        }
        assert!(serde_json::from_str::<Setting<bool>>("null").is_err());
        assert!(
            serde_json::from_str::<Setting<bool>>(r#"{"mode":"inherit","unknown":1}"#).is_err()
        );
        let s = ProjectSettings {
            codex_model: Some(" ".into()),
            ..Default::default()
        };
        assert!(s.normalize_and_resolve(&defaults()).is_err());
        let s = ProjectSettings {
            agent_instructions: Setting::Override(" a\r\nb ".into()),
            ..Default::default()
        };
        assert_eq!(
            s.normalize_and_resolve(&defaults())
                .unwrap()
                .1
                .agent_instructions,
            " a\nb "
        );
    }
    #[test]
    fn branch_and_reference_validation_is_deterministic() {
        for branch in ["main", "feature/ok"] {
            assert!(valid_branch(branch));
        }
        assert!(valid_branch(&"b".repeat(256)));
        assert!(!valid_branch(&"b".repeat(257)));
        for branch in [
            "",
            "../bad",
            "a..b",
            "x.lock",
            "x/.hidden",
            "-a",
            "a\\b",
            "a@{b",
            "a b",
            "x//b",
        ] {
            assert!(!valid_branch(branch), "{branch}");
        }
        let reference = SecretReference {
            grant_id: crate::SecretGrantId::generate(),
            version_id: crate::SecretVersionId::generate(),
            environment_name: Some("TOKEN_2".into()),
            stages: vec![
                EnvironmentStage::Validation,
                EnvironmentStage::Bootstrap,
                EnvironmentStage::Validation,
            ],
        };
        let mut s = ProjectSettings {
            secrets: vec![reference.clone()],
            ..Default::default()
        };
        assert_eq!(
            s.clone()
                .normalize_and_resolve(&defaults())
                .unwrap()
                .0
                .secrets[0]
                .stages,
            vec![EnvironmentStage::Bootstrap, EnvironmentStage::Validation]
        );
        s.secrets.push(reference);
        assert!(s.normalize_and_resolve(&defaults()).is_err());
    }

    #[test]
    fn inherited_and_overridden_targets_use_git_branch_name_rules() {
        for (branch, valid) in [
            ("@", true),
            ("HEAD", false),
            ("head", true),
            ("feature/HEAD", true),
            ("feature/@", true),
            ("@{-1}", false),
            ("-topic", false),
            ("topic.lock", false),
        ] {
            for inherit in [true, false] {
                let mut inherited = defaults();
                inherited.target_branch = inherit.then(|| branch.to_owned());
                let settings = ProjectSettings {
                    target_branch: if inherit {
                        Setting::Inherit
                    } else {
                        Setting::Override(Some(branch.to_owned()))
                    },
                    ..Default::default()
                };
                let result = settings.normalize_and_resolve(&inherited);
                assert_eq!(result.is_ok(), valid, "{branch:?}, inherit={inherit}");
                if valid {
                    assert_eq!(result.unwrap().1.target_branch.as_deref(), Some(branch));
                } else {
                    assert_eq!(result.unwrap_err().field, "target_branch");
                }
            }
        }
    }

    #[test]
    fn environment_names_are_resolved_independently_for_each_stage() {
        let base = SecretReference {
            grant_id: crate::SecretGrantId::generate(),
            version_id: crate::SecretVersionId::generate(),
            environment_name: Some("TOKEN".into()),
            stages: vec![EnvironmentStage::Bootstrap],
        };
        let alias = SecretReference {
            environment_name: Some("ALTERNATE_TOKEN".into()),
            ..base.clone()
        };
        let later = SecretReference {
            version_id: crate::SecretVersionId::generate(),
            stages: vec![EnvironmentStage::Codex],
            ..base.clone()
        };
        let a = ProjectSettings {
            secrets: vec![base.clone(), alias.clone(), later.clone()],
            ..Default::default()
        };
        let b = ProjectSettings {
            secrets: vec![later, base.clone(), alias],
            ..Default::default()
        };
        assert_eq!(
            a.normalize_and_resolve(&defaults()).unwrap(),
            b.normalize_and_resolve(&defaults()).unwrap()
        );
        let repeated_binding = SecretReference {
            stages: vec![EnvironmentStage::Bootstrap, EnvironmentStage::Validation],
            ..base.clone()
        };
        assert!(
            ProjectSettings {
                secrets: vec![base.clone(), repeated_binding],
                ..Default::default()
            }
            .normalize_and_resolve(&defaults())
            .is_err()
        );
        let collision = SecretReference {
            grant_id: crate::SecretGrantId::generate(),
            ..base.clone()
        };
        assert!(
            ProjectSettings {
                secrets: vec![base, collision],
                ..Default::default()
            }
            .normalize_and_resolve(&defaults())
            .is_err()
        );
    }

    #[test]
    fn a_registry_grant_pins_one_version() {
        let first = SecretReference {
            grant_id: crate::SecretGrantId::generate(),
            version_id: crate::SecretVersionId::generate(),
            environment_name: None,
            stages: vec![],
        };
        let mut second = SecretReference {
            version_id: crate::SecretVersionId::generate(),
            ..first.clone()
        };
        let settings = |second| ProjectSettings {
            secrets: vec![first.clone(), second],
            ..Default::default()
        };
        assert_eq!(
            settings(second.clone())
                .normalize_and_resolve(&defaults())
                .unwrap_err()
                .field,
            "secrets"
        );
        second.grant_id = crate::SecretGrantId::generate();
        assert!(settings(second).normalize_and_resolve(&defaults()).is_ok());
    }
}
