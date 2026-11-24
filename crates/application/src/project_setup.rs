//! Rust-owned setup policy. Provider receipts and submitted secrets never confer
//! readiness. Persistence supplies current facts under the project aggregate lock.
use crate::ports::providers::{
    ExternalId, InvalidProviderValue, ResourceScope, TicketLabel, TicketLabelName, TicketState,
    TicketStateGroup,
};
use linex_domain::{
    CredentialVersionId, OrganizationId, ProjectId, ProviderConnectionId, Revision,
    SettingsRevisionId, UtcTimestamp,
};
use std::collections::{BTreeMap, BTreeSet};

pub mod git;
pub mod plane;
pub mod policy;
pub mod service;
pub mod webhook;

pub const FIXED_LABELS: [&str; 5] = [
    "linex:running",
    "linex:needs-feedback",
    "linex:review",
    "linex:done",
    "linex:failed",
];

/// # Errors
/// Rejects invalid configuration rather than creating an invalid provider label.
pub fn required_labels(trigger: &str) -> Result<Vec<TicketLabelName>, InvalidProviderValue> {
    let mut names = vec![TicketLabelName::new(trigger)?];
    for fixed in FIXED_LABELS {
        let name = TicketLabelName::new(fixed)?;
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(names)
}

/// Pin every configuration/credential authority that can change the meaning of
/// an observation. A timestamp alone never makes an old snapshot current.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SetupBinding {
    pub organization_id: OrganizationId,
    pub project_id: ProjectId,
    pub project_revision: Revision,
    pub settings_id: SettingsRevisionId,
    pub plane_connection_id: ProviderConnectionId,
    pub plane_connection_revision: Revision,
    pub plane_credential_version: CredentialVersionId,
    pub plane_scope: ResourceScope,
    pub github_connection_id: ProviderConnectionId,
    pub github_app_id: i64,
    pub github_scope: ResourceScope,
    pub github_connection_revision: Revision,
    pub github_repository_observation: Option<linex_domain::ConnectionOperationId>,
    pub github_repository_id: i64,
    pub webhook_secret_version: Option<CredentialVersionId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LabelEffectState {
    /// No provider request was sent, or a provider definitively rejected it.
    Rejected,
    /// Persisted before sending. A crash or lost response cannot allow replay.
    Uncertain,
    /// Provider returned success. Independent observation is still required.
    ReportedSuccess,
    /// A subsequent complete listing independently observed an exact identity.
    Observed,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LabelSetupAction {
    AlreadyObserved,
    Create,
    ManualPermissionRequired,
    ReconciliationRequired,
    Ambiguous,
}

/// Independent full listing takes precedence over receipts. Missing after an
/// uncertain create remains blocked: eventual visibility is not a rejection.
#[must_use]
pub fn label_setup_action(
    matches: usize,
    previous: Option<LabelEffectState>,
    permission_denied: bool,
) -> LabelSetupAction {
    match matches {
        1 => LabelSetupAction::AlreadyObserved,
        2.. => LabelSetupAction::Ambiguous,
        _ if matches!(
            previous,
            Some(LabelEffectState::Uncertain | LabelEffectState::ReportedSuccess)
        ) =>
        {
            LabelSetupAction::ReconciliationRequired
        }
        _ if permission_denied => LabelSetupAction::ManualPermissionRequired,
        _ => LabelSetupAction::Create,
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LabelRequirement {
    pub name: TicketLabelName,
    /// Exactly one independent external identity, or explicit missing/ambiguous.
    pub observed_ids: Vec<ExternalId>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlaneSetupValidation {
    pub labels: Vec<LabelRequirement>,
    pub in_progress_valid: bool,
    pub done_valid: bool,
}
impl PlaneSetupValidation {
    #[must_use]
    pub fn ready(&self) -> bool {
        self.in_progress_valid
            && self.done_valid
            && !self.labels.is_empty()
            && self
                .labels
                .iter()
                .all(|label| label.observed_ids.len() == 1)
    }
}

/// Only complete bounded listings may call this validator. Foreign identities,
/// duplicate IDs and partial traversal fail before publishing any readiness.
/// # Errors
/// Rejects malformed or scope-substituted snapshots with no input reflection.
pub fn validate_plane_setup(
    scope: &ResourceScope,
    trigger: &str,
    in_progress: Option<&str>,
    done: Option<&str>,
    labels: &[TicketLabel],
    states: &[TicketState],
) -> Result<PlaneSetupValidation, InvalidProviderValue> {
    if labels.len() > 2000 || states.len() > 2000 {
        return Err(InvalidProviderValue);
    }
    let mut seen = BTreeSet::new();
    let mut by_name: BTreeMap<&str, Vec<ExternalId>> = BTreeMap::new();
    for label in labels {
        if &label.resource.scope != scope || !seen.insert(&label.resource.id) {
            return Err(InvalidProviderValue);
        }
        by_name
            .entry(label.name.as_str())
            .or_default()
            .push(label.resource.id.clone());
    }
    seen.clear();
    for state in states {
        if &state.resource.scope != scope || !seen.insert(&state.resource.id) {
            return Err(InvalidProviderValue);
        }
    }
    let selected = |id: Option<&str>, group| {
        id.is_some_and(|id| {
            states
                .iter()
                .any(|state| state.resource.id.as_str() == id && state.group == group)
        })
    };
    Ok(PlaneSetupValidation {
        labels: required_labels(trigger)?
            .into_iter()
            .map(|name| {
                let observed_ids = by_name.remove(name.as_str()).unwrap_or_default();
                LabelRequirement { name, observed_ids }
            })
            .collect(),
        in_progress_valid: selected(in_progress, TicketStateGroup::Started),
        done_valid: selected(done, TicketStateGroup::Completed) && in_progress != done,
    })
}

/// A fresh negative observation supersedes an older positive one. The repository
/// chooses the latest attempt serially, not the last network response to arrive.
#[derive(Clone, Debug)]
pub struct SetupObservation {
    pub binding: SetupBinding,
    pub observed_at: UtcTimestamp,
    pub plane: PlaneSetupValidation,
}
#[must_use]
pub fn observation_is_current(
    observation: &SetupObservation,
    current: &SetupBinding,
    now: UtcTimestamp,
) -> bool {
    observation.binding == *current && observation_time_is_current(observation.observed_at, now)
}

/// Checks the existing setup observation window using database-observed time.
#[must_use]
pub fn observation_time_is_current(observed_at: UtcTimestamp, now: UtcTimestamp) -> bool {
    // DB-observed time only. A backwards/future timestamp fails closed too.
    let age = now
        .unix_timestamp_micros()
        .checked_sub(observed_at.unix_timestamp_micros());
    age.is_some_and(|age| (0..=300_000_000).contains(&age))
}

/// Qualifies only independently observed setup facts. Later validators retain
/// their existing blockers. Ingestion availability comes from Manager composition.
pub fn apply_setup_readiness(
    blockers: &mut Vec<crate::projects::ProjectReadinessBlocker>,
    overview: &service::SetupOverview,
) {
    use crate::projects::ProjectReadinessBlocker as B;
    if overview.observation_current
        && overview
            .github
            .as_ref()
            .is_some_and(git::GitSetupResult::ready)
    {
        blockers.retain(|b| *b != B::GitHubSelectionUnavailable);
    } else if !blockers.contains(&B::GitHubSelectionUnavailable) {
        blockers.push(B::GitHubSelectionUnavailable);
    }
    if overview.observation_current
        && let Some(plane) = &overview.plane
    {
        blockers.retain(|b| *b != B::PlaneSetupPending);
        if plane
            .validation
            .labels
            .iter()
            .any(|label| label.observed_ids.len() != 1)
        {
            blockers.push(B::PlaneLabelsMissing);
        }
        if !plane.validation.in_progress_valid || !plane.validation.done_valid {
            blockers.push(B::PlaneStatesInvalid);
        }
    }
    if overview.webhook.secret_number.is_none() {
        blockers.push(B::PlaneWebhookSecretMissing);
    }
    if overview.webhook.last_authenticated_at.is_none() {
        blockers.push(B::PlaneWebhookUnverified);
    }
    if !overview.ingestion_available {
        blockers.push(B::PlaneIngestionPending);
    }
}

#[cfg(test)]
mod tests;
