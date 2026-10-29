//! Immutable configuration use-case contracts. No task or provider orchestration.
use crate::{
    AuthorizationGrant, BoxFuture, ConfigureProjectSettings, Page, PlatformAdminContext,
    projects::{ProjectFailure, ProjectMappings},
};
use linex_domain::{
    AdministrativeReason, EffectiveProjectSettings, OrganizationId, ProjectId, ProjectLifecycle,
    ProjectSettings, Revision, SettingsDefaults, SettingsRevisionId, SettingsValidationError,
    UserId, UtcTimestamp,
};

/// Submitted Bash may be parsed, never executed. Implementations must bound
/// input, concurrency, elapsed time and diagnostics and clear ambient startup
/// hooks. Failure contains only field identifiers, never script text.
pub trait ScriptSyntaxValidator: Send + Sync {
    fn validate<'a>(
        &'a self,
        field: &'static str,
        script: &'a str,
    ) -> BoxFuture<'a, Result<(), SettingsFailure>>;
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsFailure {
    Project(ProjectFailure),
    Invalid(SettingsValidationError),
    Syntax { field: &'static str },
    ValidatorUnavailable,
}
impl From<ProjectFailure> for SettingsFailure {
    fn from(value: ProjectFailure) -> Self {
        Self::Project(value)
    }
}
impl From<SettingsValidationError> for SettingsFailure {
    fn from(value: SettingsValidationError) -> Self {
        Self::Invalid(value)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsRevision {
    pub id: SettingsRevisionId,
    pub organization_id: OrganizationId,
    pub project_id: ProjectId,
    pub number: Revision,
    pub project_revision: Revision,
    pub grant_generation: Revision,
    pub author: UserId,
    pub created_at: UtcTimestamp,
    pub requested: ProjectSettings,
    pub defaults: SettingsDefaults,
    pub effective: EffectiveProjectSettings,
    pub mappings: Option<ProjectMappings>,
}

/// Only this package's validated immutable configuration can clear its blocker;
/// provider, credential, machine and secret prerequisites remain independent.
#[must_use]
pub fn settings_validation_complete(
    head: &SettingsRevision,
    mappings: Option<&ProjectMappings>,
) -> bool {
    mappings.is_some_and(|mapping| {
        mapping.validate().is_ok() && head.mappings.as_ref() == Some(mapping)
    }) && head.effective.in_progress_state.is_some()
        && head.effective.done_state.is_some()
        && head.effective.target_branch.is_some()
}

/// # Errors
/// An enabled project must retain all readiness gates after its proposed edit.
/// Draft and disabled projects can be repaired without pretending to be ready.
pub fn guard_settings_change(
    lifecycle: ProjectLifecycle,
    candidate_blockers: &[crate::projects::ProjectReadinessBlocker],
) -> Result<(), SettingsFailure> {
    if lifecycle == ProjectLifecycle::Deleting {
        return Err(crate::TenancyFailure::NotFound.into());
    }
    if lifecycle == ProjectLifecycle::Enabled && !candidate_blockers.is_empty() {
        return Err(ProjectFailure::Policy(linex_domain::ProjectPolicyError::NotReady).into());
    }
    Ok(())
}
#[derive(Clone, Debug)]
pub struct CurrentProjectSettings {
    pub project_revision: Revision,
    pub head: Option<SettingsRevision>,
    /// Initial editor values; once saved the revision owns these inputs.
    pub defaults: SettingsDefaults,
}
#[derive(Clone, Debug)]
pub struct ReplaceProjectSettings {
    pub expected_project_revision: Revision,
    pub expected_settings_number: Option<Revision>,
    pub requested: ProjectSettings,
}

/// Validate normalized effective values before the append. Called inside the
/// authorized transaction so invalid/stale writes cannot produce audit success.
/// # Errors
/// Reports safe field or validator-availability categories.
pub async fn validate_settings(
    requested: ProjectSettings,
    defaults: &SettingsDefaults,
    syntax: &dyn ScriptSyntaxValidator,
) -> Result<(ProjectSettings, EffectiveProjectSettings), SettingsFailure> {
    let (requested, effective) = requested.normalize_and_resolve(defaults)?;
    for (field, script) in [
        ("bootstrap", &effective.bootstrap),
        ("app_start", &effective.app_start),
        ("validation", &effective.validation),
        ("app_stop", &effective.app_stop),
    ] {
        syntax.validate(field, &script.body).await?;
    }
    Ok((requested, effective))
}

pub trait ProjectSettingsRepository: Send + Sync {
    fn current(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
    ) -> BoxFuture<'_, Result<CurrentProjectSettings, SettingsFailure>>;
    fn history(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        before: Option<Revision>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<SettingsRevision>, SettingsFailure>>;
    fn replace(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        command: ReplaceProjectSettings,
    ) -> BoxFuture<'_, Result<SettingsRevision, SettingsFailure>>;
}
pub trait PlatformProjectSettingsRepository: Send + Sync {
    fn current_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
    ) -> BoxFuture<'_, Result<CurrentProjectSettings, SettingsFailure>>;
    fn history_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        before: Option<Revision>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<SettingsRevision>, SettingsFailure>>;
    fn replace_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        command: ReplaceProjectSettings,
    ) -> BoxFuture<'_, Result<SettingsRevision, SettingsFailure>>;
}

/// M4 consumes this immutable reference in its task creation transaction using
/// the composite foreign key. Ordinary retries never resolve today's defaults.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskSettingsPin {
    revision: SettingsRevision,
}

/// Compact immutable reference for later task/execution foreign keys. It carries
/// identity, not permission or readiness authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SettingsRevisionReference {
    organization_id: OrganizationId,
    project_id: ProjectId,
    id: SettingsRevisionId,
    number: Revision,
}
impl SettingsRevisionReference {
    #[must_use]
    pub const fn organization_id(self) -> OrganizationId {
        self.organization_id
    }
    #[must_use]
    pub const fn project_id(self) -> ProjectId {
        self.project_id
    }
    #[must_use]
    pub const fn id(self) -> SettingsRevisionId {
        self.id
    }
    #[must_use]
    pub const fn number(self) -> Revision {
        self.number
    }
}
impl TaskSettingsPin {
    #[must_use]
    pub fn revision(&self) -> &SettingsRevision {
        &self.revision
    }
    #[must_use]
    pub fn for_retry(&self) -> Self {
        self.clone()
    }
    #[must_use]
    pub fn for_revision(&self) -> Self {
        self.clone()
    }
    #[must_use]
    pub const fn reference(&self) -> SettingsRevisionReference {
        SettingsRevisionReference {
            organization_id: self.revision.organization_id,
            project_id: self.revision.project_id,
            id: self.revision.id,
            number: self.revision.number,
        }
    }
}
/// The enclosing authorized task transaction must hold the project lock and
/// supply its freshly loaded lifecycle/readiness/head. Initial and restart use
/// this same gate. No public HTTP input can supply these repository facts.
/// # Errors
/// Rejects disabled, incomplete or mismatched head configurations.
pub fn pin_latest_settings(
    lifecycle: ProjectLifecycle,
    ready: bool,
    project: ProjectId,
    organization: OrganizationId,
    head: SettingsRevision,
) -> Result<TaskSettingsPin, SettingsFailure> {
    if head.project_id != project || head.organization_id != organization {
        return Err(crate::TenancyFailure::NotFound.into());
    }
    if lifecycle != ProjectLifecycle::Enabled
        || !ready
        || !settings_validation_complete(&head, head.mappings.as_ref())
    {
        return Err(ProjectFailure::Policy(linex_domain::ProjectPolicyError::NotReady).into());
    }
    Ok(TaskSettingsPin { revision: head })
}
impl From<crate::TenancyFailure> for SettingsFailure {
    fn from(value: crate::TenancyFailure) -> Self {
        Self::Project(value.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot(number: i64) -> SettingsRevision {
        let mut defaults = SettingsDefaults::v1(1, 7200);
        defaults.target_branch = Some("main".into());
        let requested = ProjectSettings {
            in_progress_state: Some("in-progress".into()),
            done_state: Some("done".into()),
            ..Default::default()
        };
        let (requested, effective) = requested.normalize_and_resolve(&defaults).unwrap();
        SettingsRevision {
            id: SettingsRevisionId::generate(),
            organization_id: OrganizationId::generate(),
            project_id: ProjectId::generate(),
            number: Revision::new(number).unwrap(),
            project_revision: Revision::new(number).unwrap(),
            grant_generation: Revision::new(1).unwrap(),
            author: UserId::generate(),
            created_at: UtcTimestamp::from_unix_timestamp_micros(1_800_000_000_000_000).unwrap(),
            requested,
            defaults,
            effective,
            mappings: Some(ProjectMappings {
                plane_connection_id: linex_domain::ProviderConnectionId::generate(),
                plane_discovery_id: linex_domain::ConnectionOperationId::generate(),
                plane_workspace: "team".into(),
                plane_project_id: "10000000-0000-4000-8000-000000000001".into(),
                github_connection_id: linex_domain::ProviderConnectionId::generate(),
                github_repository_id: 42,
            }),
        }
    }
    #[test]
    fn initial_retry_and_restart_keep_exact_immutable_resolution() {
        let initial = snapshot(1);
        let pin = pin_latest_settings(
            ProjectLifecycle::Enabled,
            true,
            initial.project_id,
            initial.organization_id,
            initial.clone(),
        )
        .unwrap();
        let mut latest = initial.clone();
        latest.number = Revision::new(2).unwrap();
        latest.id = SettingsRevisionId::generate();
        latest.defaults.retention_days = 14;
        latest.effective = latest
            .requested
            .clone()
            .normalize_and_resolve(&latest.defaults)
            .unwrap()
            .1;
        assert_eq!(pin.for_retry().revision(), &initial);
        assert_eq!(pin.for_revision().revision(), &initial);
        assert_eq!(pin.for_revision().reference(), pin.for_retry().reference());
        assert_eq!(pin.reference().organization_id(), initial.organization_id);
        assert_eq!(pin.reference().project_id(), initial.project_id);
        assert_eq!(pin.reference().id(), initial.id);
        assert_eq!(pin.reference().number(), initial.number);
        assert_eq!(
            pin.for_retry()
                .for_retry()
                .revision()
                .effective
                .retention_days,
            30
        );
        let restarted = pin_latest_settings(
            ProjectLifecycle::Enabled,
            true,
            latest.project_id,
            latest.organization_id,
            latest.clone(),
        )
        .unwrap();
        assert_eq!(restarted.revision(), &latest);
        assert_ne!(restarted.reference(), pin.reference());
        assert_eq!(restarted.revision().effective.retention_days, 14);
    }
    #[test]
    fn pin_requires_enabled_complete_and_matching_current_configuration() {
        let latest = snapshot(2);
        for missing in 0..4 {
            let mut incomplete = latest.clone();
            match missing {
                0 => incomplete.mappings = None,
                1 => incomplete.effective.in_progress_state = None,
                2 => incomplete.effective.done_state = None,
                _ => incomplete.effective.target_branch = None,
            }
            assert!(
                pin_latest_settings(
                    ProjectLifecycle::Enabled,
                    true,
                    incomplete.project_id,
                    incomplete.organization_id,
                    incomplete
                )
                .is_err()
            );
        }
        for state in [
            ProjectLifecycle::Draft,
            ProjectLifecycle::Disabled,
            ProjectLifecycle::Deleting,
        ] {
            assert!(
                pin_latest_settings(
                    state,
                    true,
                    latest.project_id,
                    latest.organization_id,
                    latest.clone()
                )
                .is_err()
            );
        }
        assert!(
            pin_latest_settings(
                ProjectLifecycle::Enabled,
                false,
                latest.project_id,
                latest.organization_id,
                latest.clone()
            )
            .is_err()
        );
        assert!(
            pin_latest_settings(
                ProjectLifecycle::Enabled,
                true,
                ProjectId::generate(),
                latest.organization_id,
                latest.clone()
            )
            .is_err()
        );
        assert!(
            pin_latest_settings(
                ProjectLifecycle::Enabled,
                true,
                latest.project_id,
                OrganizationId::generate(),
                latest
            )
            .is_err()
        );
    }
    #[test]
    fn settings_readiness_uses_current_mappings_and_the_candidate_configuration() {
        use crate::projects::ProjectReadinessBlocker as B;
        let head = snapshot(1);
        assert!(settings_validation_complete(&head, head.mappings.as_ref()));
        assert!(!settings_validation_complete(&head, None));
        let mut changed = head.mappings.clone().unwrap();
        changed.github_repository_id += 1;
        assert!(!settings_validation_complete(&head, Some(&changed)));
        assert!(guard_settings_change(ProjectLifecycle::Enabled, &[]).is_ok());
        for blocker in [
            B::SettingsValidationPending,
            B::PlaneSetupPending,
            B::CodexCredentialPending,
            B::MachineSelectionPending,
            B::SecretValidationPending,
        ] {
            assert!(guard_settings_change(ProjectLifecycle::Enabled, &[blocker]).is_err());
            for lifecycle in [ProjectLifecycle::Draft, ProjectLifecycle::Disabled] {
                assert!(guard_settings_change(lifecycle, &[blocker]).is_ok());
            }
        }
        assert!(guard_settings_change(ProjectLifecycle::Deleting, &[]).is_err());
    }
}
