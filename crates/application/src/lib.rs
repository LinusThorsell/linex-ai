//! Application-layer foundations for the Linex modular monolith.

pub mod context;
pub mod error;
pub mod ports;

pub use context::{PlatformAdminContext, PlatformScope, TenantContext};
pub use error::DiagnosticError;
pub use ports::{Clock, SystemClock};
