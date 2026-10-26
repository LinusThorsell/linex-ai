//! Connection lifecycle and lease policy, independent of SQL and transports.
use super::{ConnectionHealth, ConnectionOperationKind, ConnectionOperationState};
use crate::TenancyFailure;
use linex_domain::UtcTimestamp;
pub const MAX_CONNECTION_ATTEMPTS: u16 = 4;
pub const MAX_PENDING_CONNECTION_OPERATIONS: i64 = 4;
pub const CONNECTION_LEASE_SECONDS: u32 = 90;

/// Allow polling a full lease interval after the last deadline before a new
/// request may reclaim an abandoned slot. All times are database-observed.
#[must_use]
pub fn operation_is_abandoned(
    state: ConnectionOperationState,
    created_at: UtcTimestamp,
    lease_until: Option<UtcTimestamp>,
    retry_at: Option<UtcTimestamp>,
    now: UtcTimestamp,
) -> bool {
    let last_deadline = created_at
        .max(lease_until.unwrap_or(created_at))
        .max(retry_at.unwrap_or(created_at));
    !state.terminal()
        && now.unix_timestamp_micros() - last_deadline.unix_timestamp_micros()
            >= i128::from(CONNECTION_LEASE_SECONDS) * 1_000_000
}

#[must_use]
pub fn owner_operation_may_continue(
    active: bool,
    role: Option<linex_domain::OrganizationRole>,
) -> bool {
    active && role == Some(linex_domain::OrganizationRole::Owner)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClaimDecision {
    Wait,
    Fail,
    Claim,
}
#[derive(Clone, Copy, Debug)]
pub struct ClaimFacts {
    pub state: ConnectionOperationState,
    pub lease_until: Option<UtcTimestamp>,
    pub retry_at: Option<UtcTimestamp>,
    pub attempts: u16,
    pub revision_is_current: bool,
}
#[must_use]
pub fn decide_claim(facts: ClaimFacts, now: UtcTimestamp) -> ClaimDecision {
    if facts.state.terminal()
        || facts.lease_until.is_some_and(|t| t > now)
        || facts.retry_at.is_some_and(|t| t > now)
    {
        return ClaimDecision::Wait;
    }
    if facts.attempts >= MAX_CONNECTION_ATTEMPTS || !facts.revision_is_current {
        return ClaimDecision::Fail;
    }
    ClaimDecision::Claim
}

/// # Errors
/// Rejects inconsistent discovery completion, excess cardinality and unchecked results.
pub fn completion_state(
    kind: ConnectionOperationKind,
    health: ConnectionHealth,
    count: usize,
    complete: bool,
    retry: Option<u32>,
) -> Result<ConnectionOperationState, TenancyFailure> {
    if count > 2000
        || health == ConnectionHealth::Unchecked
        || (complete
            && (health != ConnectionHealth::Healthy
                || kind != ConnectionOperationKind::Discover
                || retry.is_some()))
    {
        return Err(TenancyFailure::InvalidInput);
    }
    Ok(if retry.is_some() {
        ConnectionOperationState::Pending
    } else if health == ConnectionHealth::Healthy {
        ConnectionOperationState::Succeeded
    } else {
        ConnectionOperationState::Failed
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(n: i64) -> UtcTimestamp {
        UtcTimestamp::from_unix_timestamp_micros(n * 1_000_000).unwrap()
    }
    #[test]
    fn abandoned_slots_wait_for_deadlines_and_polling_grace() {
        for state in [
            ConnectionOperationState::Pending,
            ConnectionOperationState::Running,
        ] {
            assert!(!operation_is_abandoned(state, t(0), None, None, t(89)));
            assert!(operation_is_abandoned(state, t(0), None, None, t(90)));
            for (lease, retry) in [
                (Some(t(100)), None),
                (None, Some(t(100))),
                (Some(t(50)), Some(t(100))),
            ] {
                assert!(!operation_is_abandoned(state, t(0), lease, retry, t(189)));
                assert!(operation_is_abandoned(state, t(0), lease, retry, t(190)));
            }
        }
        for state in [
            ConnectionOperationState::Succeeded,
            ConnectionOperationState::Failed,
            ConnectionOperationState::Canceled,
        ] {
            assert!(!operation_is_abandoned(state, t(0), None, None, t(1000)));
        }
    }
    #[test]
    fn lease_and_retry_deadlines_are_inclusive_and_attempts_are_bounded() {
        let facts = ClaimFacts {
            state: ConnectionOperationState::Running,
            lease_until: Some(t(10)),
            retry_at: None,
            attempts: 1,
            revision_is_current: true,
        };
        assert_eq!(decide_claim(facts, t(9)), ClaimDecision::Wait);
        assert_eq!(decide_claim(facts, t(10)), ClaimDecision::Claim);
        assert_eq!(
            decide_claim(
                ClaimFacts {
                    retry_at: Some(t(11)),
                    ..facts
                },
                t(10)
            ),
            ClaimDecision::Wait
        );
        assert_eq!(
            decide_claim(
                ClaimFacts {
                    attempts: 4,
                    ..facts
                },
                t(10)
            ),
            ClaimDecision::Fail
        );
        assert_eq!(
            decide_claim(
                ClaimFacts {
                    revision_is_current: false,
                    ..facts
                },
                t(10)
            ),
            ClaimDecision::Fail
        );
        assert_eq!(
            decide_claim(
                ClaimFacts {
                    state: ConnectionOperationState::Canceled,
                    ..facts
                },
                t(10)
            ),
            ClaimDecision::Wait
        );
    }
    #[test]
    fn success_cannot_claim_setup_or_incomplete_discovery() {
        assert!(
            completion_state(
                ConnectionOperationKind::Test,
                ConnectionHealth::Healthy,
                0,
                true,
                None
            )
            .is_err()
        );
        assert!(
            completion_state(
                ConnectionOperationKind::Discover,
                ConnectionHealth::Denied,
                0,
                true,
                None
            )
            .is_err()
        );
        assert!(
            completion_state(
                ConnectionOperationKind::Discover,
                ConnectionHealth::Healthy,
                2001,
                true,
                None
            )
            .is_err()
        );
        assert_eq!(
            completion_state(
                ConnectionOperationKind::Discover,
                ConnectionHealth::RateLimited,
                0,
                false,
                Some(60)
            )
            .unwrap(),
            ConnectionOperationState::Pending
        );
    }
    #[test]
    fn delayed_connection_authority_requires_a_current_active_owner() {
        use linex_domain::OrganizationRole;
        assert!(owner_operation_may_continue(
            true,
            Some(OrganizationRole::Owner)
        ));
        for role in [
            None,
            Some(OrganizationRole::Member),
            Some(OrganizationRole::Owner),
        ] {
            assert!(!owner_operation_may_continue(false, role));
        }
        assert!(!owner_operation_may_continue(true, None));
        assert!(!owner_operation_may_continue(
            true,
            Some(OrganizationRole::Member)
        ));
    }
}
