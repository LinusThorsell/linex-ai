//! Relational workflow vocabulary and structural execution-history validation.
//!
//! These checks protect storage invariants. M4.3 owns task transition guards;
//! an observation or a successful storage append is never verification authority.
use crate::{DomainEventId, UtcTimestamp};
use serde::{Deserialize, Serialize};
use thiserror::Error;

macro_rules! vocabulary {
    ($name:ident { $($variant:ident => $wire:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
        pub enum $name { $(#[serde(rename=$wire)] $variant),+ }
        impl $name {
            #[must_use]
            pub const fn as_str(self) -> &'static str { match self { $(Self::$variant => $wire),+ } }
            /// # Errors
            /// Rejects unknown persisted vocabulary without guessing a state.
            pub fn parse(value: &str) -> Result<Self, HistoryError> {
                match value { $($wire => Ok(Self::$variant)),+, _ => Err(HistoryError::Inconsistent) }
            }
        }
    };
}
vocabulary!(TaskLifecycle {
    Queued=>"queued", Provisioning=>"provisioning", Assessing=>"assessing",
    Implementing=>"implementing", Validating=>"validating", AwaitingFeedback=>"awaiting_feedback",
    AwaitingReview=>"awaiting_review", RevisionQueued=>"revision_queued", MergeQueued=>"merge_queued",
    Merging=>"merging", Completed=>"completed", Canceling=>"canceling", Canceled=>"canceled", Failed=>"failed"
});
impl TaskLifecycle {
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Canceled | Self::Failed)
    }
}
vocabulary!(SchedulingStatus { Eligible=>"eligible", Paused=>"paused", NotApplicable=>"not_applicable" });
vocabulary!(PauseReason { PlatformMaintenance=>"platform_maintenance", OrganizationSuspended=>"organization_suspended", ProjectDisabled=>"project_disabled", CredentialRateLimited=>"credential_rate_limited", CredentialUnhealthy=>"credential_unhealthy", SecretUnavailable=>"secret_unavailable", WaitingForCapacity=>"waiting_for_capacity", ConcurrencyLimit=>"concurrency_limit", ProviderOutage=>"provider_outage", PrerequisitesUnavailable=>"prerequisites_unavailable" });
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskScheduling {
    pub status: SchedulingStatus,
    pub reason: Option<PauseReason>,
    pub until: Option<UtcTimestamp>,
}
impl TaskScheduling {
    /// # Errors
    /// Rejects mixed scheduling fields and schedulable terminal lifecycles.
    pub fn validate(self, lifecycle: TaskLifecycle) -> Result<Self, HistoryError> {
        if (self.status == SchedulingStatus::Paused) != self.reason.is_some()
            || (self.until.is_some() && self.status != SchedulingStatus::Paused)
            || (lifecycle.is_terminal() && self.status != SchedulingStatus::NotApplicable)
        {
            return Err(HistoryError::InvalidInput);
        }
        Ok(self)
    }
}
vocabulary!(AttemptType { Readiness=>"readiness", Implementation=>"implementation", Revision=>"revision", Retry=>"retry", Restart=>"restart", CheckRepair=>"check_repair", ConflictRepair=>"conflict_repair" });
vocabulary!(ExecutionPhase { Pending=>"pending", Assessing=>"assessing", Implementing=>"implementing", Validating=>"validating", Succeeded=>"succeeded", Feedback=>"feedback", Failed=>"failed", Canceled=>"canceled" });
impl ExecutionPhase {
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Feedback | Self::Failed | Self::Canceled
        )
    }
}
vocabulary!(ExecutionFactKind { Created=>"created", Phase=>"phase", Epoch=>"epoch", Stage=>"stage", Terminal=>"terminal" });
vocabulary!(WorkflowOrigin { Plane=>"plane", GitHub=>"github", Ui=>"ui", Manager=>"manager" });
vocabulary!(TaskCommandKind { Continue=>"continue", Steer=>"steer", Cancel=>"cancel", Retry=>"retry", Restart=>"restart", Merge=>"merge" });
vocabulary!(Stage { Readiness=>"readiness", Implementation=>"implementation", Bootstrap=>"bootstrap", AppStart=>"app_start", Validation=>"validation", AppStop=>"app_stop", Git=>"git", Runtime=>"runtime" });
vocabulary!(StageDisposition { Observed=>"observed", Passed=>"passed", Failed=>"failed", NotConfigured=>"not_configured", Uncertain=>"uncertain" });

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum HistoryError {
    #[error("stale execution revision or fencing identity")]
    Stale,
    #[error("execution is terminal")]
    Terminal,
    #[error("inconsistent execution history")]
    Inconsistent,
    #[error("invalid workflow input")]
    InvalidInput,
}

/// Current assignment routing, with no worker authentication/capability meaning.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AssignmentFact {
    pub id: DomainEventId,
    pub epoch: i64,
    pub fence: i64,
    pub revoked: bool,
    pub recorded_at: UtcTimestamp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExecutionProjection {
    pub revision: i64,
    pub phase: ExecutionPhase,
    pub fence: i64,
    pub assignment_id: Option<DomainEventId>,
    pub deadline: Option<UtcTimestamp>,
    pub started_at: Option<UtcTimestamp>,
    pub ended_at: Option<UtcTimestamp>,
    pub updated_at: UtcTimestamp,
}
impl ExecutionProjection {
    #[must_use]
    pub const fn initial(created_at: UtcTimestamp) -> Self {
        Self {
            revision: 1,
            phase: ExecutionPhase::Pending,
            fence: 0,
            assignment_id: None,
            deadline: None,
            started_at: None,
            ended_at: None,
            updated_at: created_at,
        }
    }
    /// # Errors
    /// Rejects terminal projections and stale revision/fencing identities.
    pub fn check_expected(self, expected: ExecutionExpectation) -> Result<(), HistoryError> {
        if self.phase.is_terminal() {
            return Err(HistoryError::Terminal);
        }
        if self.revision != expected.revision
            || self.fence != expected.fence
            || self.assignment_id != expected.assignment_id
        {
            return Err(HistoryError::Stale);
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExecutionExpectation {
    pub revision: i64,
    pub fence: i64,
    pub assignment_id: Option<DomainEventId>,
}
impl From<ExecutionProjection> for ExecutionExpectation {
    fn from(value: ExecutionProjection) -> Self {
        Self {
            revision: value.revision,
            fence: value.fence,
            assignment_id: value.assignment_id,
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExecutionFact {
    pub id: DomainEventId,
    pub kind: ExecutionFactKind,
    pub prior_revision: i64,
    pub projection: ExecutionProjection,
}
/// Storage changes only. Callers must supply independently authorized domain
/// decisions; this vocabulary is not a task transition or worker result API.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecutionAppend {
    Phase {
        phase: ExecutionPhase,
        deadline: Option<UtcTimestamp>,
    },
    Epoch {
        id: DomainEventId,
        revoked: bool,
    },
    Stage,
    Terminal {
        outcome: ExecutionPhase,
    },
}

/// # Errors
/// Rejects stale or terminal writes, invalid storage changes and clock regression.
pub fn append_projection(
    current: ExecutionProjection,
    expected: ExecutionExpectation,
    change: ExecutionAppend,
    now: UtcTimestamp,
) -> Result<(ExecutionFactKind, ExecutionProjection), HistoryError> {
    current.check_expected(expected)?;
    if now < current.updated_at {
        return Err(HistoryError::Inconsistent);
    }
    let mut next = current;
    next.revision = next
        .revision
        .checked_add(1)
        .ok_or(HistoryError::Inconsistent)?;
    next.updated_at = now;
    let kind = match change {
        ExecutionAppend::Phase { phase, deadline } => {
            if phase.is_terminal() || phase == ExecutionPhase::Pending {
                return Err(HistoryError::InvalidInput);
            }
            next.phase = phase;
            next.deadline = deadline;
            next.started_at = next.started_at.or(Some(now));
            ExecutionFactKind::Phase
        }
        ExecutionAppend::Epoch { id, revoked } => {
            if Some(id) == current.assignment_id {
                return Err(HistoryError::InvalidInput);
            }
            next.fence = next
                .fence
                .checked_add(1)
                .ok_or(HistoryError::Inconsistent)?;
            next.assignment_id = if revoked { None } else { Some(id) };
            ExecutionFactKind::Epoch
        }
        ExecutionAppend::Stage => ExecutionFactKind::Stage,
        ExecutionAppend::Terminal { outcome } => {
            if !outcome.is_terminal() {
                return Err(HistoryError::InvalidInput);
            }
            next.phase = outcome;
            next.fence = next
                .fence
                .checked_add(1)
                .ok_or(HistoryError::Inconsistent)?;
            next.deadline = None;
            next.ended_at = Some(now);
            ExecutionFactKind::Terminal
        }
    };
    Ok((kind, next))
}

/// Replay fails closed on gaps, unused/foreign assignments, late facts, fence
/// regression, mismatched terminal result or timestamps. It never repairs history.
/// # Errors
/// Returns `Inconsistent` for missing, reordered, contradictory or late facts.
pub fn reconstruct_execution(
    created_at: UtcTimestamp,
    facts: &[ExecutionFact],
    assignments: &[AssignmentFact],
    terminal: Option<ExecutionPhase>,
) -> Result<ExecutionProjection, HistoryError> {
    let Some(first) = facts.first() else {
        return Err(HistoryError::Inconsistent);
    };
    let mut current = ExecutionProjection::initial(created_at);
    if first.kind != ExecutionFactKind::Created
        || first.prior_revision != 0
        || first.projection != current
    {
        return Err(HistoryError::Inconsistent);
    }
    let mut assignment_index = 0;
    for fact in &facts[1..] {
        if fact.prior_revision != current.revision {
            return Err(HistoryError::Inconsistent);
        }
        let change = match fact.kind {
            ExecutionFactKind::Created => return Err(HistoryError::Inconsistent),
            ExecutionFactKind::Phase => ExecutionAppend::Phase {
                phase: fact.projection.phase,
                deadline: fact.projection.deadline,
            },
            ExecutionFactKind::Stage => ExecutionAppend::Stage,
            ExecutionFactKind::Terminal => ExecutionAppend::Terminal {
                outcome: fact.projection.phase,
            },
            ExecutionFactKind::Epoch => {
                let a = assignments
                    .get(assignment_index)
                    .ok_or(HistoryError::Inconsistent)?;
                assignment_index += 1;
                if a.epoch
                    != i64::try_from(assignment_index).map_err(|_| HistoryError::Inconsistent)?
                    || a.fence != current.fence + 1
                    || (if a.revoked { None } else { Some(a.id) }) != fact.projection.assignment_id
                    || a.recorded_at != fact.projection.updated_at
                {
                    return Err(HistoryError::Inconsistent);
                }
                ExecutionAppend::Epoch {
                    id: a.id,
                    revoked: a.revoked,
                }
            }
        };
        let (_, next) =
            append_projection(current, current.into(), change, fact.projection.updated_at)
                .map_err(|_| HistoryError::Inconsistent)?;
        if next != fact.projection {
            return Err(HistoryError::Inconsistent);
        }
        current = next;
    }
    if assignment_index != assignments.len()
        || (if current.phase.is_terminal() {
            Some(current.phase)
        } else {
            None
        }) != terminal
    {
        return Err(HistoryError::Inconsistent);
    }
    Ok(current)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn time(seconds: i64) -> UtcTimestamp {
        UtcTimestamp::from_unix_timestamp_micros(seconds * 1_000_000).unwrap()
    }
    fn append(facts: &mut Vec<ExecutionFact>, change: ExecutionAppend, second: i64) {
        let current = facts.last().unwrap().projection;
        let (kind, projection) =
            append_projection(current, current.into(), change, time(second)).unwrap();
        facts.push(ExecutionFact {
            id: DomainEventId::generate(),
            kind,
            prior_revision: current.revision,
            projection,
        });
    }
    fn initial() -> Vec<ExecutionFact> {
        vec![ExecutionFact {
            id: DomainEventId::generate(),
            kind: ExecutionFactKind::Created,
            prior_revision: 0,
            projection: ExecutionProjection::initial(time(1)),
        }]
    }
    #[test]
    fn readiness_attempt_can_continue_and_projection_reconstructs_exactly() {
        let mut facts = initial();
        let id = DomainEventId::generate();
        append(&mut facts, ExecutionAppend::Epoch { id, revoked: false }, 2);
        append(
            &mut facts,
            ExecutionAppend::Phase {
                phase: ExecutionPhase::Assessing,
                deadline: Some(time(100)),
            },
            3,
        );
        append(&mut facts, ExecutionAppend::Stage, 4);
        append(
            &mut facts,
            ExecutionAppend::Phase {
                phase: ExecutionPhase::Implementing,
                deadline: Some(time(200)),
            },
            5,
        );
        append(
            &mut facts,
            ExecutionAppend::Phase {
                phase: ExecutionPhase::Validating,
                deadline: None,
            },
            6,
        );
        append(
            &mut facts,
            ExecutionAppend::Terminal {
                outcome: ExecutionPhase::Succeeded,
            },
            7,
        );
        let a = AssignmentFact {
            id,
            epoch: 1,
            fence: 1,
            revoked: false,
            recorded_at: time(2),
        };
        assert_eq!(
            reconstruct_execution(time(1), &facts, &[a], Some(ExecutionPhase::Succeeded)),
            Ok(facts.last().unwrap().projection)
        );
        assert_eq!(facts.last().unwrap().projection.started_at, Some(time(3)));
        assert_eq!(facts.last().unwrap().projection.fence, 2);
        assert_eq!(AttemptType::Readiness.as_str(), "readiness");
    }
    #[test]
    fn replacement_revocation_and_terminal_reject_stale_authoritative_writes() {
        let original = ExecutionProjection::initial(time(1));
        let id = DomainEventId::generate();
        let (_, assigned) = append_projection(
            original,
            original.into(),
            ExecutionAppend::Epoch { id, revoked: false },
            time(2),
        )
        .unwrap();
        assert_eq!(
            assigned.check_expected(original.into()),
            Err(HistoryError::Stale)
        );
        let (_, replaced) = append_projection(
            assigned,
            assigned.into(),
            ExecutionAppend::Epoch {
                id: DomainEventId::generate(),
                revoked: false,
            },
            time(3),
        )
        .unwrap();
        let (_, revoked) = append_projection(
            replaced,
            replaced.into(),
            ExecutionAppend::Epoch {
                id: DomainEventId::generate(),
                revoked: true,
            },
            time(4),
        )
        .unwrap();
        assert_eq!(revoked.assignment_id, None);
        for old in [original, assigned, replaced] {
            assert_eq!(revoked.check_expected(old.into()), Err(HistoryError::Stale));
        }
        for phase in [
            ExecutionPhase::Succeeded,
            ExecutionPhase::Feedback,
            ExecutionPhase::Failed,
            ExecutionPhase::Canceled,
        ] {
            let (_, ended) = append_projection(
                revoked,
                revoked.into(),
                ExecutionAppend::Terminal { outcome: phase },
                time(5),
            )
            .unwrap();
            assert_eq!(
                append_projection(ended, ended.into(), ExecutionAppend::Stage, time(6)),
                Err(HistoryError::Terminal)
            );
        }
    }
    #[test]
    fn reconstruction_rejects_gaps_changed_projections_and_inconsistent_results() {
        let mut facts = initial();
        append(
            &mut facts,
            ExecutionAppend::Phase {
                phase: ExecutionPhase::Assessing,
                deadline: None,
            },
            2,
        );
        append(&mut facts, ExecutionAppend::Stage, 3);
        for index in 0..facts.len() {
            let mut changed = facts.clone();
            changed[index].projection.fence += 1;
            assert_eq!(
                reconstruct_execution(time(1), &changed, &[], None),
                Err(HistoryError::Inconsistent)
            );
            let mut missing = facts.clone();
            missing.remove(index);
            if index + 1 < facts.len() {
                assert_eq!(
                    reconstruct_execution(time(1), &missing, &[], None),
                    Err(HistoryError::Inconsistent)
                );
            } else {
                assert_ne!(
                    reconstruct_execution(time(1), &missing, &[], None).unwrap(),
                    facts.last().unwrap().projection
                );
            }
        }
        assert_eq!(
            reconstruct_execution(time(1), &facts, &[], Some(ExecutionPhase::Succeeded)),
            Err(HistoryError::Inconsistent)
        );
        append(
            &mut facts,
            ExecutionAppend::Terminal {
                outcome: ExecutionPhase::Canceled,
            },
            4,
        );
        assert_eq!(
            reconstruct_execution(time(1), &facts, &[], None),
            Err(HistoryError::Inconsistent)
        );
        assert_eq!(
            reconstruct_execution(time(1), &facts, &[], Some(ExecutionPhase::Failed)),
            Err(HistoryError::Inconsistent)
        );
        let mut late = facts.clone();
        late.push(facts[1]);
        assert_eq!(
            reconstruct_execution(time(1), &late, &[], Some(ExecutionPhase::Canceled)),
            Err(HistoryError::Inconsistent)
        );
    }
    #[test]
    fn assignment_history_and_database_time_are_required() {
        let mut facts = initial();
        let id = DomainEventId::generate();
        append(&mut facts, ExecutionAppend::Epoch { id, revoked: false }, 2);
        let a = AssignmentFact {
            id,
            epoch: 1,
            fence: 1,
            revoked: false,
            recorded_at: time(2),
        };
        assert!(reconstruct_execution(time(1), &facts, &[a], None).is_ok());
        for bad in [
            AssignmentFact { epoch: 2, ..a },
            AssignmentFact { fence: 2, ..a },
            AssignmentFact {
                recorded_at: time(1),
                ..a
            },
            AssignmentFact {
                id: DomainEventId::generate(),
                ..a
            },
            AssignmentFact { revoked: true, ..a },
        ] {
            assert_eq!(
                reconstruct_execution(time(1), &facts, &[bad], None),
                Err(HistoryError::Inconsistent)
            );
        }
        assert_eq!(
            reconstruct_execution(time(1), &facts, &[], None),
            Err(HistoryError::Inconsistent)
        );
        assert_eq!(
            reconstruct_execution(time(1), &facts, &[a, a], None),
            Err(HistoryError::Inconsistent)
        );
        let current = facts[1].projection;
        assert_eq!(
            append_projection(current, current.into(), ExecutionAppend::Stage, time(1)),
            Err(HistoryError::Inconsistent)
        );
    }
    #[test]
    fn lifecycle_terminal_classification_includes_feedback_and_review_as_active() {
        for state in [
            TaskLifecycle::Queued,
            TaskLifecycle::AwaitingFeedback,
            TaskLifecycle::AwaitingReview,
            TaskLifecycle::Canceling,
        ] {
            assert!(!state.is_terminal());
        }
        for state in [
            TaskLifecycle::Completed,
            TaskLifecycle::Canceled,
            TaskLifecycle::Failed,
        ] {
            assert!(state.is_terminal());
        }
        assert!(TaskLifecycle::parse("paused").is_err());
    }
    #[test]
    fn scheduling_fields_are_independent_and_terminal_states_cannot_schedule() {
        for lifecycle in [
            TaskLifecycle::Queued,
            TaskLifecycle::AwaitingFeedback,
            TaskLifecycle::AwaitingReview,
            TaskLifecycle::Completed,
            TaskLifecycle::Canceled,
            TaskLifecycle::Failed,
        ] {
            for status in [
                SchedulingStatus::Eligible,
                SchedulingStatus::Paused,
                SchedulingStatus::NotApplicable,
            ] {
                for reason in [None, Some(PauseReason::CredentialRateLimited)] {
                    for until in [None, Some(time(100))] {
                        let fields = TaskScheduling {
                            status,
                            reason,
                            until,
                        };
                        let valid = (status == SchedulingStatus::Paused) == reason.is_some()
                            && (until.is_none() || status == SchedulingStatus::Paused)
                            && (!lifecycle.is_terminal()
                                || status == SchedulingStatus::NotApplicable);
                        assert_eq!(fields.validate(lifecycle).is_ok(), valid);
                    }
                }
            }
        }
    }
}
