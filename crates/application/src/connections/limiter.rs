//! Conservative shared-budget policy; storage supplies database-observed time.
use crate::{
    BoxFuture, TenancyFailure,
    connections::{ConnectionAuthority, ConnectionLease},
    ports::providers::RateObservation,
};
use linex_domain::UtcTimestamp;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RequestPriority {
    Routine,
    Critical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RatePolicy {
    capacity: u32,
    reserve: u32,
    window_seconds: u32,
}
impl RatePolicy {
    /// # Errors
    /// Rejects unbounded capacities/windows and a reserve that consumes all budget.
    pub fn new(capacity: u32, reserve: u32, window_seconds: u32) -> Result<Self, TenancyFailure> {
        if capacity == 0
            || capacity > 10_000
            || reserve >= capacity
            || window_seconds == 0
            || window_seconds > 3600
        {
            return Err(TenancyFailure::InvalidInput);
        }
        Ok(Self {
            capacity,
            reserve,
            window_seconds,
        })
    }
    #[must_use]
    pub const fn capacity(self) -> u32 {
        self.capacity
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RateState {
    pub remaining: u32,
    pub resets_at: UtcTimestamp,
    pub blocked_until: UtcTimestamp,
    pub generation: i64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Reservation {
    pub generation: i64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Admission {
    Reserved(Reservation),
    WaitUntil(UtcTimestamp),
}

fn plus_seconds(now: UtcTimestamp, seconds: u32) -> Result<UtcTimestamp, TenancyFailure> {
    let micros = now.unix_timestamp_micros() + i128::from(seconds) * 1_000_000;
    UtcTimestamp::from_unix_timestamp_micros(
        i64::try_from(micros).map_err(|_| TenancyFailure::Internal)?,
    )
    .map_err(|_| TenancyFailure::Internal)
}
/// Policy runs while the adapter holds the per-connection row lock.
/// # Errors
/// Rejects invalid persisted generations and out-of-range timestamps.
pub fn reserve(
    state: &mut RateState,
    policy: RatePolicy,
    now: UtcTimestamp,
    priority: RequestPriority,
) -> Result<Admission, TenancyFailure> {
    if state.generation < 0 {
        return Err(TenancyFailure::Internal);
    }
    if now < state.blocked_until {
        return Ok(Admission::WaitUntil(state.blocked_until));
    }
    if now >= state.resets_at {
        state.remaining = policy.capacity;
        state.resets_at = plus_seconds(now, policy.window_seconds)?;
        state.generation = state
            .generation
            .checked_add(1)
            .ok_or(TenancyFailure::Internal)?;
    }
    let floor = match priority {
        RequestPriority::Routine => policy.reserve,
        RequestPriority::Critical => 0,
    };
    if state.remaining <= floor {
        return Ok(Admission::WaitUntil(state.resets_at));
    }
    state.remaining -= 1;
    Ok(Admission::Reserved(Reservation {
        generation: state.generation,
    }))
}

/// Observations only tighten live windows. An old response cannot replenish tokens
/// or shorten a throttle, even after another replica has begun a new generation.
/// # Errors
/// Rejects timestamp overflow.
pub fn observe(
    state: &mut RateState,
    reservation: Reservation,
    rate: &RateObservation,
    throttled: bool,
    now: UtcTimestamp,
) -> Result<(), TenancyFailure> {
    if let Some(seconds) = rate.retry_after_seconds {
        state.blocked_until = state.blocked_until.max(plus_seconds(now, seconds.max(1))?);
    }
    if throttled {
        state.blocked_until = state.blocked_until.max(
            rate.reset_at
                .filter(|t| *t > now)
                .unwrap_or(plus_seconds(now, 60)?),
        );
        state.remaining = 0;
    }
    if reservation.generation == state.generation {
        if let Some(remaining) = rate.remaining {
            state.remaining = state.remaining.min(remaining);
        }
        if let Some(reset) = rate.reset_at {
            state.resets_at = state.resets_at.max(reset);
        }
    }
    Ok(())
}

/// Every HTTP request, including work-item reads, must pass this shared gate.
pub trait ConnectionRequestGate: Send + Sync {
    fn reserve(
        &self,
        authority: ConnectionAuthority,
        lease: ConnectionLease,
        policy: RatePolicy,
        priority: RequestPriority,
    ) -> BoxFuture<'_, Result<Admission, TenancyFailure>>;
    fn observe(
        &self,
        authority: ConnectionAuthority,
        lease: ConnectionLease,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(seconds: i64) -> UtcTimestamp {
        UtcTimestamp::from_unix_timestamp_micros(seconds * 1_000_000).unwrap()
    }
    #[test]
    fn routine_preserves_reserve_and_boundary_resets_exactly_once() {
        let policy = RatePolicy::new(5, 2, 60).unwrap();
        let mut s = RateState {
            remaining: 0,
            resets_at: t(0),
            blocked_until: t(0),
            generation: 0,
        };
        for _ in 0..3 {
            assert!(matches!(
                reserve(&mut s, policy, t(10), RequestPriority::Routine).unwrap(),
                Admission::Reserved(_)
            ));
        }
        assert_eq!(
            reserve(&mut s, policy, t(69), RequestPriority::Routine).unwrap(),
            Admission::WaitUntil(t(70))
        );
        for _ in 0..2 {
            assert!(matches!(
                reserve(&mut s, policy, t(69), RequestPriority::Critical).unwrap(),
                Admission::Reserved(_)
            ));
        }
        assert_eq!(
            reserve(&mut s, policy, t(69), RequestPriority::Critical).unwrap(),
            Admission::WaitUntil(t(70))
        );
        assert_eq!(
            reserve(&mut s, policy, t(70), RequestPriority::Routine).unwrap(),
            Admission::Reserved(Reservation { generation: 2 })
        );
        assert_eq!(s.remaining, 4);
    }
    #[test]
    fn stale_observations_never_reopen_throttle_or_replenish_budget() {
        let mut s = RateState {
            remaining: 3,
            resets_at: t(60),
            blocked_until: t(0),
            generation: 2,
        };
        observe(
            &mut s,
            Reservation { generation: 2 },
            &RateObservation {
                remaining: Some(0),
                reset_at: Some(t(90)),
                retry_after_seconds: Some(100),
            },
            true,
            t(10),
        )
        .unwrap();
        observe(
            &mut s,
            Reservation { generation: 2 },
            &RateObservation {
                remaining: Some(60),
                reset_at: Some(t(20)),
                retry_after_seconds: Some(1),
            },
            false,
            t(11),
        )
        .unwrap();
        assert_eq!(s.remaining, 0);
        assert_eq!(s.blocked_until, t(110));
        assert_eq!(s.resets_at, t(90));
        let p = RatePolicy::new(5, 1, 60).unwrap();
        assert_eq!(
            reserve(&mut s, p, t(109), RequestPriority::Critical).unwrap(),
            Admission::WaitUntil(t(110))
        );
        reserve(&mut s, p, t(110), RequestPriority::Routine).unwrap();
        observe(
            &mut s,
            Reservation { generation: 2 },
            &RateObservation {
                remaining: Some(99),
                reset_at: Some(t(1000)),
                retry_after_seconds: None,
            },
            false,
            t(111),
        )
        .unwrap();
        assert_eq!(s.remaining, 4);
        assert_eq!(s.resets_at, t(170));
    }
}
