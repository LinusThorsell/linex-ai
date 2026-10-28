//! Project lifecycle policy; inputs are authoritative facts, never agent claims.

use crate::{OrganizationName, Revision, UtcTimestamp};

/// Non-unique project display name, with the same canonical bounds as tenants.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectName(OrganizationName);
impl ProjectName {
    /// # Errors
    /// Rejects empty, control-bearing or overlong normalized names.
    pub fn new(value: &str) -> Result<Self, ProjectPolicyError> {
        OrganizationName::new(value)
            .map(Self)
            .map_err(|_| ProjectPolicyError::InvalidName)
    }
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectLifecycle {
    Draft,
    Enabled,
    Disabled,
    Deleting,
}
impl ProjectLifecycle {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Enabled => "enabled",
            Self::Disabled => "disabled",
            Self::Deleting => "deleting",
        }
    }
    #[must_use]
    pub const fn permits_ordinary_read(self) -> bool {
        !matches!(self, Self::Deleting)
    }
    #[must_use]
    pub const fn permits_scheduling(self) -> bool {
        matches!(self, Self::Enabled)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectPolicyError {
    InvalidName,
    RevisionConflict,
    InvalidTransition,
    NotReady,
    NonterminalTasks,
    ConfirmationMismatch,
    RecoveryExpired,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectTransition {
    Enable,
    Disable,
    Delete,
    Restore,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectCancellation {
    None,
    Queued,
    All,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectTransitionDecision {
    pub next: ProjectLifecycle,
    pub cancellation: ProjectCancellation,
    pub revoke_grants: bool,
    pub recovery_deadline: Option<UtcTimestamp>,
}

pub const PROJECT_RECOVERY_MICROS: i64 = 7 * 24 * 60 * 60 * 1_000_000;

/// Decides under the project lock, using fresh authority and database time.
///
/// # Errors
/// Rejects stale revisions, illegal transitions, incomplete readiness, incorrect
/// typed confirmation and restores at or beyond the recovery deadline.
#[allow(clippy::too_many_arguments)]
pub fn decide_project_transition(
    current: ProjectLifecycle,
    revision: Revision,
    expected: Revision,
    action: ProjectTransition,
    name: &ProjectName,
    confirmation: Option<&str>,
    ready: bool,
    database_now: UtcTimestamp,
    recovery_deadline: Option<UtcTimestamp>,
) -> Result<ProjectTransitionDecision, ProjectPolicyError> {
    use ProjectLifecycle as S;
    use ProjectTransition as A;
    if revision != expected {
        return Err(ProjectPolicyError::RevisionConflict);
    }
    let (next, cancellation, revoke_grants, deadline) = match (current, action) {
        (S::Draft | S::Disabled, A::Enable) => {
            if !ready {
                return Err(ProjectPolicyError::NotReady);
            }
            (S::Enabled, ProjectCancellation::None, false, None)
        }
        (S::Draft | S::Enabled, A::Disable) => {
            (S::Disabled, ProjectCancellation::Queued, false, None)
        }
        (S::Draft | S::Enabled | S::Disabled, A::Delete) => {
            if confirmation != Some(name.as_str()) {
                return Err(ProjectPolicyError::ConfirmationMismatch);
            }
            let micros = i64::try_from(database_now.unix_timestamp_micros())
                .ok()
                .and_then(|now| now.checked_add(PROJECT_RECOVERY_MICROS))
                .ok_or(ProjectPolicyError::InvalidTransition)?;
            let deadline = UtcTimestamp::from_unix_timestamp_micros(micros)
                .map_err(|_| ProjectPolicyError::InvalidTransition)?;
            (S::Deleting, ProjectCancellation::All, true, Some(deadline))
        }
        (S::Deleting, A::Restore) => {
            if recovery_deadline.is_none_or(|deadline| database_now >= deadline) {
                return Err(ProjectPolicyError::RecoveryExpired);
            }
            (S::Disabled, ProjectCancellation::None, false, None)
        }
        _ => return Err(ProjectPolicyError::InvalidTransition),
    };
    Ok(ProjectTransitionDecision {
        next,
        cancellation,
        revoke_grants,
        recovery_deadline: deadline,
    })
}

/// Destructive mapping edits cannot move a task's provider identity.
/// # Errors
/// Rejects a changed selection while any task is nonterminal, or while enabled.
pub fn guard_project_remap(
    state: ProjectLifecycle,
    changed: bool,
    nonterminal_tasks: u64,
) -> Result<(), ProjectPolicyError> {
    if !state.permits_ordinary_read() {
        return Err(ProjectPolicyError::InvalidTransition);
    }
    if changed && nonterminal_tasks != 0 {
        return Err(ProjectPolicyError::NonterminalTasks);
    }
    if changed && state == ProjectLifecycle::Enabled {
        return Err(ProjectPolicyError::InvalidTransition);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn now() -> UtcTimestamp {
        UtcTimestamp::from_unix_timestamp_micros(1_800_000_000_000_000).unwrap()
    }
    fn decide(
        state: ProjectLifecycle,
        action: ProjectTransition,
        ready: bool,
    ) -> Result<ProjectTransitionDecision, ProjectPolicyError> {
        decide_project_transition(
            state,
            Revision::new(2).unwrap(),
            Revision::new(2).unwrap(),
            action,
            &ProjectName::new("Café").unwrap(),
            Some("Café"),
            ready,
            now(),
            Some(UtcTimestamp::from_unix_timestamp_micros(1_800_000_000_000_001).unwrap()),
        )
    }
    #[test]
    fn lifecycle_matrix() {
        use ProjectLifecycle as S;
        use ProjectTransition as A;
        for state in [S::Draft, S::Enabled, S::Disabled, S::Deleting] {
            for action in [A::Enable, A::Disable, A::Delete, A::Restore] {
                let valid = matches!(
                    (state, action),
                    (S::Draft | S::Disabled, A::Enable)
                        | (S::Draft | S::Enabled, A::Disable)
                        | (S::Draft | S::Enabled | S::Disabled, A::Delete)
                        | (S::Deleting, A::Restore)
                );
                assert_eq!(
                    decide(state, action, true).is_ok(),
                    valid,
                    "{state:?} {action:?}"
                );
            }
        }
        assert_eq!(
            decide(S::Draft, A::Enable, false),
            Err(ProjectPolicyError::NotReady)
        );
        let deleted = decide(S::Enabled, A::Delete, true).unwrap();
        assert_eq!(deleted.cancellation, ProjectCancellation::All);
        assert!(deleted.revoke_grants);
        assert_eq!(
            deleted.recovery_deadline.unwrap().unix_timestamp_micros()
                - now().unix_timestamp_micros(),
            i128::from(PROJECT_RECOVERY_MICROS)
        );
        assert_eq!(
            decide(S::Enabled, A::Disable, true).unwrap().cancellation,
            ProjectCancellation::Queued
        );
        assert!(!decide(S::Deleting, A::Restore, true).unwrap().revoke_grants);
    }
    #[test]
    fn recovery_boundaries_confirmation_and_stale_revision() {
        for delta in [-1, 0, 1] {
            let deadline = UtcTimestamp::from_unix_timestamp_micros(
                i64::try_from(now().unix_timestamp_micros()).unwrap() + delta,
            )
            .unwrap();
            let result = decide_project_transition(
                ProjectLifecycle::Deleting,
                Revision::new(3).unwrap(),
                Revision::new(3).unwrap(),
                ProjectTransition::Restore,
                &ProjectName::new("Name").unwrap(),
                None,
                false,
                now(),
                Some(deadline),
            );
            assert_eq!(result.is_ok(), delta > 0);
        }
        for confirmation in [None, Some("café"), Some(" Café"), Some("Cafe\u{301}")] {
            assert_eq!(
                decide_project_transition(
                    ProjectLifecycle::Draft,
                    Revision::new(1).unwrap(),
                    Revision::new(1).unwrap(),
                    ProjectTransition::Delete,
                    &ProjectName::new(" Café ").unwrap(),
                    confirmation,
                    false,
                    now(),
                    None
                ),
                Err(ProjectPolicyError::ConfirmationMismatch)
            );
        }
        assert_eq!(
            decide_project_transition(
                ProjectLifecycle::Draft,
                Revision::new(2).unwrap(),
                Revision::new(1).unwrap(),
                ProjectTransition::Enable,
                &ProjectName::new("x").unwrap(),
                None,
                true,
                now(),
                None
            ),
            Err(ProjectPolicyError::RevisionConflict)
        );
    }
    #[test]
    fn remapping_preserves_nonterminal_tasks_and_deletion_denies_access() {
        for state in [
            ProjectLifecycle::Draft,
            ProjectLifecycle::Enabled,
            ProjectLifecycle::Disabled,
        ] {
            assert_eq!(
                guard_project_remap(state, true, 1),
                Err(ProjectPolicyError::NonterminalTasks)
            );
            assert!(guard_project_remap(state, false, 1).is_ok());
        }
        assert!(guard_project_remap(ProjectLifecycle::Disabled, true, 0).is_ok());
        assert!(!ProjectLifecycle::Deleting.permits_ordinary_read());
        for state in [
            ProjectLifecycle::Draft,
            ProjectLifecycle::Disabled,
            ProjectLifecycle::Deleting,
        ] {
            assert!(!state.permits_scheduling());
        }
        assert_eq!(ProjectName::new("  Cafe\u{301} ").unwrap().as_str(), "Café");
        for invalid in [String::new(), "bad\nname".to_owned(), "x".repeat(121)] {
            assert!(ProjectName::new(&invalid).is_err());
        }
    }
}
