//! Injectable UTC wall-clock access.

use std::time::SystemTime;

use linex_domain::UtcTimestamp;

/// Supplies Manager-observed UTC time to application services.
pub trait Clock: Send + Sync {
    /// Returns the current canonical UTC timestamp.
    fn now(&self) -> UtcTimestamp;
}

/// Production wall clock backed by the operating system.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> UtcTimestamp {
        UtcTimestamp::from_system_time(SystemTime::now())
            .expect("the system clock must be within the canonical RFC 3339 range")
    }
}
