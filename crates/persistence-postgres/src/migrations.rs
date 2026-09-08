//! Embedded, forward-only migrations and the explicit migration workflow.

use std::borrow::Cow;

use sqlx::{
    Connection, SqlSafeStr,
    migrate::{Migration, MigrationType, Migrator},
    postgres::PgConnection,
};

use crate::{
    MigrationDatabaseOptions, PersistenceError, PersistenceErrorKind, RuntimeDatabaseOptions,
    compatibility::{self, ExpectedIdentity},
};

pub(crate) const MIN_SCHEMA_VERSION: i64 = 8;
pub(crate) const MAX_SCHEMA_VERSION: i64 = 8;

const MIGRATION_1: &str =
    include_str!("../../../migrations/00000000000001_identity_tenant_foundation.sql");
const MIGRATION_2: &str =
    include_str!("../../../migrations/00000000000002_rls_context_and_runtime_grants.sql");
const MIGRATION_3: &str =
    include_str!("../../../migrations/00000000000003_github_oauth_identity.sql");
const MIGRATION_4: &str =
    include_str!("../../../migrations/00000000000004_server_side_sessions.sql");
const MIGRATION_5: &str =
    include_str!("../../../migrations/00000000000005_retain_session_rotation_lineage.sql");
const MIGRATION_6: &str =
    include_str!("../../../migrations/00000000000006_organization_membership_administration.sql");
const MIGRATION_7: &str =
    include_str!("../../../migrations/00000000000007_project_roles_authorization_kernel.sql");
const MIGRATION_8: &str =
    include_str!("../../../migrations/00000000000008_tenant_rls_safe_projections.sql");

pub(crate) fn embedded_migrator() -> Migrator {
    let mut migrator = Migrator::with_migrations(vec![
        Migration::new(
            1,
            Cow::Borrowed("identity tenant foundation"),
            MigrationType::Simple,
            MIGRATION_1.into_sql_str(),
            false,
        ),
        Migration::new(
            2,
            Cow::Borrowed("rls context and runtime grants"),
            MigrationType::Simple,
            MIGRATION_2.into_sql_str(),
            false,
        ),
        Migration::new(
            3,
            Cow::Borrowed("github oauth identity"),
            MigrationType::Simple,
            MIGRATION_3.into_sql_str(),
            false,
        ),
        Migration::new(
            4,
            Cow::Borrowed("server side sessions"),
            MigrationType::Simple,
            MIGRATION_4.into_sql_str(),
            false,
        ),
        Migration::new(
            5,
            Cow::Borrowed("retain session rotation lineage"),
            MigrationType::Simple,
            MIGRATION_5.into_sql_str(),
            false,
        ),
        Migration::new(
            6,
            Cow::Borrowed("organization membership administration"),
            MigrationType::Simple,
            MIGRATION_6.into_sql_str(),
            false,
        ),
        Migration::new(
            7,
            Cow::Borrowed("project roles authorization kernel"),
            MigrationType::Simple,
            MIGRATION_7.into_sql_str(),
            false,
        ),
        Migration::new(
            8,
            Cow::Borrowed("tenant rls safe projections"),
            MigrationType::Simple,
            MIGRATION_8.into_sql_str(),
            false,
        ),
    ]);
    migrator.create_schema("linex");
    migrator.dangerous_set_table_name("linex._sqlx_migrations");
    migrator.set_ignore_missing(false);
    migrator.set_locking(true);
    migrator
}

/// Explicit migration workflow requiring both offline and runtime identities.
pub struct PostgresMigrator {
    migration: MigrationDatabaseOptions,
    runtime: RuntimeDatabaseOptions,
}

impl PostgresMigrator {
    #[must_use]
    pub const fn new(migration: MigrationDatabaseOptions, runtime: RuntimeDatabaseOptions) -> Self {
        Self { migration, runtime }
    }

    /// Verify role separation, run pending migrations under `SQLx`'s PostgreSQL
    /// advisory lock, and independently verify the resulting installation.
    ///
    /// # Errors
    ///
    /// Returns a value-free persistence category when connection, role,
    /// migration, ownership, grant, RLS, or history verification fails.
    pub async fn migrate(&self) -> Result<(), PersistenceError> {
        if !self.runtime.same_endpoint(&self.migration) {
            return Err(PersistenceError::new(
                PersistenceErrorKind::InvalidConfiguration,
            ));
        }

        let mut migration_connection =
            PgConnection::connect_with(self.migration.connect())
                .await
                .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?;
        let mut runtime_connection = PgConnection::connect_with(self.runtime.connect())
            .await
            .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?;

        compatibility::verify_server_and_session(&mut migration_connection).await?;
        compatibility::verify_server_and_session(&mut runtime_connection).await?;
        let migration_identity =
            compatibility::verify_migration_role(&mut migration_connection).await?;
        let runtime_identity = compatibility::verify_runtime_role(&mut runtime_connection).await?;
        if migration_identity.role == runtime_identity.role {
            return Err(PersistenceError::new(PersistenceErrorKind::InsecureRole));
        }

        embedded_migrator()
            .run(&mut migration_connection)
            .await
            .map_err(|_| PersistenceError::new(PersistenceErrorKind::MigrationFailed))?;

        compatibility::verify_owned_schema(
            &mut migration_connection,
            ExpectedIdentity::Exact(&migration_identity.role),
        )
        .await?;
        compatibility::verify_runtime_installation(&mut runtime_connection).await?;
        compatibility::verify_history(&mut runtime_connection).await?;
        Ok(())
    }
}
