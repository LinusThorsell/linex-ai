//! PostgreSQL persistence adapter for the Linex Manager.
//!
//! `SQLx` and PostgreSQL transport types are deliberately confined to this crate.
//! Callers receive opaque options and safe, value-free result classifications.

mod compatibility;
mod context;
mod error;
mod migrations;
mod options;
mod pool;

pub use error::{PersistenceError, PersistenceErrorKind};
pub use migrations::PostgresMigrator;
pub use options::{ConnectionSecurity, MigrationDatabaseOptions, RuntimeDatabaseOptions};
pub use pool::{PostgresPersistence, ReadinessState, RuntimePoolConfig};

#[cfg(test)]
mod tests;
