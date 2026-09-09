//! Value-free persistence failure classifications.

use core::fmt;

use thiserror::Error;

/// Stable internal categories safe to cross the adapter boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PersistenceErrorKind {
    InvalidConfiguration,
    Unavailable,
    UnsupportedServer,
    InvalidSession,
    InsecureRole,
    InsecureSchema,
    InsecurePrivileges,
    InsecureStructure,
    InsecureRls,
    AbandonedMigrationHistory,
    MigrationFailed,
    SchemaIncompatible,
}

impl PersistenceErrorKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidConfiguration => "invalid_configuration",
            Self::Unavailable => "unavailable",
            Self::UnsupportedServer => "unsupported_server",
            Self::InvalidSession => "invalid_session",
            Self::InsecureRole => "insecure_role",
            Self::InsecureSchema => "insecure_schema",
            Self::InsecurePrivileges => "insecure_privileges",
            Self::InsecureStructure => "insecure_structure",
            Self::InsecureRls => "insecure_rls",
            Self::AbandonedMigrationHistory => "abandoned_migration_history",
            Self::MigrationFailed => "migration_failed",
            Self::SchemaIncompatible => "schema_incompatible",
        }
    }
}

impl fmt::Display for PersistenceErrorKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Persistence error that intentionally retains no URL, SQL, driver error, or tenant data.
#[derive(Clone, Copy, Eq, Error, PartialEq)]
#[error("PostgreSQL operation failed: {kind}")]
pub struct PersistenceError {
    kind: PersistenceErrorKind,
}

impl PersistenceError {
    pub(crate) const fn new(kind: PersistenceErrorKind) -> Self {
        Self { kind }
    }

    #[must_use]
    pub const fn kind(self) -> PersistenceErrorKind {
        self.kind
    }
}

impl fmt::Debug for PersistenceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PersistenceError")
            .field("kind", &self.kind.as_str())
            .finish()
    }
}
