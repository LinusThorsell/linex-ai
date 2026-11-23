//! Rust-owned Plane delivery admission and new-task eligibility.
mod admission;
mod eligibility;
mod processing;
mod ticket_read;

pub use admission::*;
pub use eligibility::{Eligibility, EligibilityFacts, SchedulingAuthority, evaluate_eligibility};
pub use processing::*;
pub use ticket_read::*;
