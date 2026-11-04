//! Deterministic setup lifecycle/effect policy. SQL persists these decisions.
use super::{
    LabelEffectState, LabelSetupAction, label_setup_action,
    service::{SetupFailureCode, SetupOperationState},
};
use crate::{
    TenancyFailure,
    ports::providers::{
        EffectCertainty, EffectReceipt, ExternalId, FailureKind, ProviderFailure, ProviderResult,
    },
};
use linex_domain::{ProjectRole, ProviderEffectId, UtcTimestamp};
pub const SETUP_LEASE_SECONDS: u32 = 90;
pub const MAX_SETUP_ATTEMPTS: u16 = 4;

#[must_use]
pub fn configuration_invalidates(state: SetupOperationState) -> bool {
    matches!(
        state,
        SetupOperationState::Pending | SetupOperationState::Running
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetupClaimDecision {
    Wait,
    CancelStale,
    FailExhausted,
    Claim,
}
#[derive(Clone, Copy)]
pub struct SetupClaimFacts {
    pub state: SetupOperationState,
    pub attempts: u16,
    pub lease_until: Option<UtcTimestamp>,
    pub retry_at: Option<UtcTimestamp>,
    pub actor_matches: bool,
    pub binding_current: bool,
}
#[must_use]
pub fn decide_claim(facts: SetupClaimFacts, now: UtcTimestamp) -> SetupClaimDecision {
    if !facts.actor_matches
        || !matches!(
            facts.state,
            SetupOperationState::Pending | SetupOperationState::Running
        )
        || facts.lease_until.is_some_and(|time| time > now)
        || facts.retry_at.is_some_and(|time| time > now)
    {
        return SetupClaimDecision::Wait;
    }
    if !facts.binding_current {
        return SetupClaimDecision::CancelStale;
    }
    if facts.attempts >= MAX_SETUP_ATTEMPTS {
        return SetupClaimDecision::FailExhausted;
    }
    SetupClaimDecision::Claim
}
#[must_use]
pub fn abandoned(
    state: SetupOperationState,
    created: UtcTimestamp,
    lease: Option<UtcTimestamp>,
    retry: Option<UtcTimestamp>,
    now: UtcTimestamp,
) -> bool {
    matches!(
        state,
        SetupOperationState::Pending | SetupOperationState::Running
    ) && now.unix_timestamp_micros()
        - created
            .max(lease.unwrap_or(created))
            .max(retry.unwrap_or(created))
            .unix_timestamp_micros()
        >= i128::from(SETUP_LEASE_SECONDS) * 1_000_000
}
#[must_use]
pub fn actor_may_continue(
    active: bool,
    owner: bool,
    role: Option<ProjectRole>,
    administrative: bool,
) -> bool {
    active
        && (administrative || crate::projects::require_project_manager(owner, role, false).is_ok())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LabelDisposition {
    Uncertain,
    Rejected,
    ReportedSuccess,
    PermissionDenied,
    Observed,
}
impl LabelDisposition {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Uncertain => "uncertain",
            Self::Rejected => "rejected",
            Self::ReportedSuccess => "reported_success",
            Self::PermissionDenied => "permission_denied",
            Self::Observed => "observed",
        }
    }
    #[must_use]
    pub const fn effect_state(self) -> LabelEffectState {
        match self {
            Self::Uncertain => LabelEffectState::Uncertain,
            Self::ReportedSuccess => LabelEffectState::ReportedSuccess,
            Self::Observed => LabelEffectState::Observed,
            Self::Rejected | Self::PermissionDenied => LabelEffectState::Rejected,
        }
    }
}
#[must_use]
pub fn may_send_label(previous: Option<LabelDisposition>) -> bool {
    // An explicit new setup attempt may retry a definitively rejected create.
    // Unknown and reported-only results always require separate observation.
    label_setup_action(0, previous.map(LabelDisposition::effect_state), false)
        == LabelSetupAction::Create
}
/// # Errors
/// A mismatched receipt cannot be attributed to this durable effect.
pub fn label_result(
    effect: ProviderEffectId,
    result: &ProviderResult<EffectReceipt>,
) -> Result<(LabelDisposition, Option<ExternalId>), TenancyFailure> {
    Ok(match result {
        Ok(receipt) if receipt.value.effect_id == effect => (
            LabelDisposition::ReportedSuccess,
            Some(receipt.value.provider_id.clone()),
        ),
        Ok(_) => return Err(TenancyFailure::Forbidden),
        Err(error) if error.certainty == EffectCertainty::Unknown => {
            (LabelDisposition::Uncertain, None)
        }
        Err(error) if error.kind == FailureKind::Denied => {
            (LabelDisposition::PermissionDenied, None)
        }
        Err(_) => (LabelDisposition::Rejected, None),
    })
}
pub struct SetupCompletion {
    pub state: SetupOperationState,
    pub error: Option<SetupFailureCode>,
    pub retry: Option<u32>,
    pub reset: Option<UtcTimestamp>,
}
#[must_use]
pub fn completion(
    error: Option<&ProviderFailure>,
    retry: Option<u32>,
    attempt: u16,
) -> SetupCompletion {
    let Some(error) = error else {
        return SetupCompletion {
            state: SetupOperationState::Succeeded,
            error: None,
            retry: None,
            reset: None,
        };
    };
    let code = match error.kind {
        FailureKind::Denied => SetupFailureCode::PermissionMissing,
        FailureKind::Missing => SetupFailureCode::ResourceMissing,
        FailureKind::Throttled => SetupFailureCode::RateLimited,
        FailureKind::Transient => SetupFailureCode::Unavailable,
        _ => SetupFailureCode::InvalidResponse,
    };
    let retry = retry.filter(|_| {
        attempt < MAX_SETUP_ATTEMPTS
            && matches!(error.kind, FailureKind::Throttled | FailureKind::Transient)
    });
    SetupCompletion {
        state: if retry.is_some() {
            SetupOperationState::Pending
        } else {
            SetupOperationState::Failed
        },
        error: Some(code),
        retry,
        reset: error.metadata.rate.reset_at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn time(seconds: i64) -> UtcTimestamp {
        UtcTimestamp::from_unix_timestamp_micros(seconds * 1_000_000).unwrap()
    }
    #[test]
    fn exact_deadline_fences_and_attempt_bound_are_explicit() {
        for now in [9, 10, 11] {
            for attempts in [0, 1, 3, 4] {
                for current in [false, true] {
                    let decision = decide_claim(
                        SetupClaimFacts {
                            state: SetupOperationState::Running,
                            attempts,
                            lease_until: Some(time(10)),
                            retry_at: None,
                            actor_matches: true,
                            binding_current: current,
                        },
                        time(now),
                    );
                    assert_eq!(
                        decision,
                        if now < 10 {
                            SetupClaimDecision::Wait
                        } else if !current {
                            SetupClaimDecision::CancelStale
                        } else if attempts >= 4 {
                            SetupClaimDecision::FailExhausted
                        } else {
                            SetupClaimDecision::Claim
                        }
                    );
                }
            }
        }
        for state in [
            SetupOperationState::Succeeded,
            SetupOperationState::Failed,
            SetupOperationState::Canceled,
        ] {
            assert_eq!(
                decide_claim(
                    SetupClaimFacts {
                        state,
                        attempts: 1,
                        lease_until: None,
                        retry_at: None,
                        actor_matches: true,
                        binding_current: true
                    },
                    time(20)
                ),
                SetupClaimDecision::Wait
            );
        }
        assert!(!abandoned(
            SetupOperationState::Pending,
            time(0),
            None,
            Some(time(100)),
            time(189)
        ));
        assert!(abandoned(
            SetupOperationState::Pending,
            time(0),
            None,
            Some(time(100)),
            time(190)
        ));
    }
    #[test]
    fn only_rejected_or_independently_observed_creates_can_be_sent_again() {
        for state in [
            LabelDisposition::Uncertain,
            LabelDisposition::ReportedSuccess,
        ] {
            assert!(!may_send_label(Some(state)));
        }
        for state in [
            LabelDisposition::Rejected,
            LabelDisposition::PermissionDenied,
            LabelDisposition::Observed,
        ] {
            assert!(may_send_label(Some(state)));
        }
        assert!(may_send_label(None));
    }
}
