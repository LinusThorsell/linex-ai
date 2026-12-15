//! PostgreSQL persistence adapter for the Linex Manager.
//!
//! `SQLx` and PostgreSQL transport types are deliberately confined to this crate.
//! Callers receive opaque options and safe, value-free result classifications.

mod authorization;
mod codex_catalog;
mod codex_credentials;
mod codex_execution;
mod compatibility;
mod connection_catalog;
mod connections;
mod context;
mod error;
mod github_catalog;
mod github_connections;
mod identity;
mod key_lifecycle;
mod migrations;
mod oauth;
mod options;
mod outbox_catalog;
mod plane_ingestion;
mod plane_ingestion_catalog;
mod pool;
mod project_catalog;
mod projects;
mod rate_limit;
mod secrets;
mod session;
mod settings_catalog;
mod setup_catalog;
mod task_transition_catalog;
mod tenancy;

pub use error::{PersistenceError, PersistenceErrorKind};
pub use key_lifecycle::RotationDispatch;
pub use migrations::PostgresMigrator;
pub use options::{ConnectionSecurity, MigrationDatabaseOptions, RuntimeDatabaseOptions};
pub use pool::{PostgresPersistence, ReadinessState, RuntimePoolConfig, SessionPolicy};

#[cfg(test)]
mod tests;

mod workflow;

mod workflow_catalog;
