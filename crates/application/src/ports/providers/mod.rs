//! Provider observations, never authoritative workflow state or authorization.
//!
//! All tenant calls require current application authority AND a bound resource.
//! Routing fields alone grant no access. Adapters must resolve credentials from
//! that binding, never from request content. See docs/development/provider-contracts.md.
//!
//! Behavioral fakes are absent from the production library:
//! ```compile_fail,E0432
//! use linex_application::ports::providers::BehavioralProvider;
//! ```
//! Normalized provider values are not public transport DTOs:
//! ```compile_fail,E0277
//! use linex_application::ports::providers::UntrustedText;
//! let content = UntrustedText::new("private source").unwrap();
//! let _ = serde_json::to_string(&content);
//! ```

mod agent;
mod codex_auth;
mod compute;
mod git;
mod git_installation;
mod git_setup;
mod object;
mod ticket;
mod ticket_setup;
mod ticket_webhook;
mod values;

pub use agent::*;
pub use codex_auth::*;
pub use compute::*;
pub use git::*;
pub use git_installation::*;
pub use git_setup::*;
pub use object::*;
pub use ticket::*;
pub use ticket_setup::*;
pub use ticket_webhook::*;
pub use values::*;
