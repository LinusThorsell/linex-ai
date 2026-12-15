//! Embedded, forward-only migrations and the explicit migration workflow.

use std::borrow::Cow;

use sqlx::{
    Connection, SqlSafeStr,
    migrate::{Migrate, Migration, MigrationType, Migrator},
    postgres::PgConnection,
};

use crate::{
    MigrationDatabaseOptions, PersistenceError, PersistenceErrorKind, RuntimeDatabaseOptions,
    compatibility::{self, ExpectedIdentity},
};

pub(crate) const MIN_SCHEMA_VERSION: i64 = 29;
pub(crate) const MAX_SCHEMA_VERSION: i64 = 29;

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
const MIGRATION_9: &str = include_str!("../../../migrations/00000000000009_plane_connections.sql");
const MIGRATION_10: &str =
    include_str!("../../../migrations/00000000000010_github_app_connections.sql");

const MIGRATION_11: &str =
    include_str!("../../../migrations/00000000000011_github_webhook_admission.sql");
const MIGRATION_12: &str =
    include_str!("../../../migrations/00000000000012_project_mappings_lifecycle.sql");
const MIGRATION_13: &str =
    include_str!("../../../migrations/00000000000013_immutable_project_settings.sql");
const MIGRATION_14: &str =
    include_str!("../../../migrations/00000000000014_project_setup_readiness.sql");

const MIGRATION_15: &str =
    include_str!("../../../migrations/00000000000015_task_execution_foundation.sql");

const MIGRATION_16: &str =
    include_str!("../../../migrations/00000000000016_shared_provider_deliveries.sql");
const MIGRATION_17: &str =
    include_str!("../../../migrations/00000000000017_plane_delivery_ingestion.sql");
const MIGRATION_18: &str =
    include_str!("../../../migrations/00000000000018_task_transition_intents.sql");
const MIGRATION_19: &str = include_str!("../../../migrations/00000000000019_durable_task_jobs.sql");
const MIGRATION_20: &str =
    include_str!("../../../migrations/00000000000020_transactional_provider_outbox.sql");

const MIGRATION_21: &str =
    include_str!("../../../migrations/00000000000021_task_read_metadata.sql");
const MIGRATION_22: &str =
    include_str!("../../../migrations/00000000000022_merge_effect_routing.sql");
const MIGRATION_23: &str =
    include_str!("../../../migrations/00000000000023_leased_git_effect_recovery.sql");
const MIGRATION_24: &str =
    include_str!("../../../migrations/00000000000024_credential_key_lifecycle.sql");
const MIGRATION_25: &str = include_str!("../../../migrations/00000000000025_codex_credentials.sql");
const MIGRATION_26: &str =
    include_str!("../../../migrations/00000000000026_codex_execution_credentials.sql");
const MIGRATION_27: &str =
    include_str!("../../../migrations/00000000000027_github_installation_discovery.sql");

const MIGRATION_28: &str =
    include_str!("../../../migrations/00000000000028_project_secret_registry.sql");
const MIGRATION_29: &str =
    include_str!("../../../migrations/00000000000029_oci_credential_check.sql");

// Independently pinned from Git commit 83647b5. These are deliberately not
// derived from Git, the current migration files, or SQLx's embedded migrator.
// Versions 1 and 2 did not change during M2R, so an old history is actionable
// only after a later checksum proves that it is the abandoned baseline.
const ABANDONED_MIGRATION_CHECKSUMS: [&str; 8] = [
    "127611e3d2c0f085ab380de5c00c1ab8c1cbb937754026b951e09b441e7ce7c56220f439707f27f99c4df2f85c8e2efb",
    "9d86200c98bae16e33737c87d1fbace0c10202b31ef9fdb9259cd482a69edef356b96e0f91b13dbd1b1f3937141ca924",
    "77231ea9ae3160a549ca31b93b8696fa727522b1b0611ad23fc4e96cf42156e270c57e267a07a0d3285206f8e0193ca4",
    "0914ead198accb5c7cf51cfd0aaf34e359bf81ce2a3a06673967ce7a3af45fad33f047b3a12842d69e8cddc3c17b32b9",
    "19cbb9c6c017f62c8c9c44a02529eb7cbec46c014f0e6944564967968631c615904b9fae6bb070641975d628a108c18b",
    "944a58ba4f35e91db61477bc1a9b98789156df061710bc274b7fd7528737b9028d010a3fc7a096558d4704f49e439ea7",
    "b99c0515fb4242c2013d8cfeb43e613bb7ec234afe758bc8b2a86e88d858f996ca5e49f1b320084838b4f7262d3ffa46",
    "7eb9a672d65ef6d239ffd69365e7c911e4dbaa36b7a23315e3b1adbcbd0584013f7e80a3fdc81d995f88b3d2361b3cc5",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MigrationHistoryPreflight {
    CurrentOrEmpty,
    Abandoned,
    Other,
}

#[allow(
    clippy::too_many_lines,
    reason = "explicit append-only migration bindings retain the independently verified frozen history"
)]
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
        Migration::new(
            9,
            Cow::Borrowed("plane connections"),
            MigrationType::Simple,
            MIGRATION_9.into_sql_str(),
            false,
        ),
        Migration::new(
            10,
            Cow::Borrowed("github app connections"),
            MigrationType::Simple,
            MIGRATION_10.into_sql_str(),
            false,
        ),
        Migration::new(
            11,
            Cow::Borrowed("github webhook admission"),
            MigrationType::Simple,
            MIGRATION_11.into_sql_str(),
            false,
        ),
        Migration::new(
            12,
            Cow::Borrowed("project mappings lifecycle"),
            MigrationType::Simple,
            MIGRATION_12.into_sql_str(),
            false,
        ),
        Migration::new(
            13,
            Cow::Borrowed("immutable project settings"),
            MigrationType::Simple,
            MIGRATION_13.into_sql_str(),
            false,
        ),
        Migration::new(
            14,
            Cow::Borrowed("project setup readiness"),
            MigrationType::Simple,
            MIGRATION_14.into_sql_str(),
            false,
        ),
        Migration::new(
            15,
            Cow::Borrowed("task execution foundation"),
            MigrationType::Simple,
            MIGRATION_15.into_sql_str(),
            false,
        ),
        Migration::new(
            16,
            Cow::Borrowed("shared provider deliveries"),
            MigrationType::Simple,
            MIGRATION_16.into_sql_str(),
            false,
        ),
        Migration::new(
            17,
            Cow::Borrowed("plane delivery ingestion"),
            MigrationType::Simple,
            MIGRATION_17.into_sql_str(),
            false,
        ),
        Migration::new(
            18,
            Cow::Borrowed("task transition intents"),
            MigrationType::Simple,
            MIGRATION_18.into_sql_str(),
            false,
        ),
        Migration::new(
            19,
            Cow::Borrowed("durable task jobs"),
            MigrationType::Simple,
            MIGRATION_19.into_sql_str(),
            false,
        ),
        Migration::new(
            20,
            Cow::Borrowed("transactional provider outbox"),
            MigrationType::Simple,
            MIGRATION_20.into_sql_str(),
            false,
        ),
        Migration::new(
            21,
            Cow::Borrowed("task read metadata"),
            MigrationType::Simple,
            MIGRATION_21.into_sql_str(),
            false,
        ),
        Migration::new(
            22,
            Cow::Borrowed("merge effect routing"),
            MigrationType::Simple,
            MIGRATION_22.into_sql_str(),
            false,
        ),
        Migration::new(
            23,
            Cow::Borrowed("leased git effect recovery"),
            MigrationType::Simple,
            MIGRATION_23.into_sql_str(),
            false,
        ),
        Migration::new(
            24,
            Cow::Borrowed("credential key lifecycle"),
            MigrationType::Simple,
            MIGRATION_24.into_sql_str(),
            false,
        ),
        Migration::new(
            25,
            Cow::Borrowed("codex credentials"),
            MigrationType::Simple,
            MIGRATION_25.into_sql_str(),
            false,
        ),
        Migration::new(
            26,
            Cow::Borrowed("codex execution credentials"),
            MigrationType::Simple,
            MIGRATION_26.into_sql_str(),
            false,
        ),
        Migration::new(
            27,
            Cow::Borrowed("github installation discovery"),
            MigrationType::Simple,
            MIGRATION_27.into_sql_str(),
            false,
        ),
        Migration::new(
            28,
            Cow::Borrowed("project secret registry"),
            MigrationType::Simple,
            MIGRATION_28.into_sql_str(),
            false,
        ),
        Migration::new(
            29,
            Cow::Borrowed("oci credential check"),
            MigrationType::Simple,
            MIGRATION_29.into_sql_str(),
            false,
        ),
    ]);
    migrator.create_schema("linex");
    migrator.dangerous_set_table_name("linex._sqlx_migrations");
    migrator.set_ignore_missing(false);
    migrator.set_locking(true);
    migrator
}

fn classify_migration_history(
    migrator: &Migrator,
    rows: &[(i64, bool, String)],
) -> MigrationHistoryPreflight {
    if rows.is_empty() {
        return MigrationHistoryPreflight::CurrentOrEmpty;
    }
    if rows
        .iter()
        .enumerate()
        .any(|(index, (version, success, _))| {
            *version
                != i64::try_from(index + 1)
                    .expect("migration history fits the configured migration count")
                || !success
        })
    {
        return MigrationHistoryPreflight::Other;
    }

    let current = migrator.iter().collect::<Vec<_>>();
    let is_current = rows.iter().zip(&current).all(|(row, migration)| {
        row.0 == migration.version && row.2 == checksum_hex(migration.checksum.as_ref())
    });
    if is_current {
        return MigrationHistoryPreflight::CurrentOrEmpty;
    }

    let is_abandoned = rows.len() <= ABANDONED_MIGRATION_CHECKSUMS.len()
        && rows
            .iter()
            .zip(ABANDONED_MIGRATION_CHECKSUMS)
            .all(|((_, _, checksum), expected)| checksum == expected);
    if is_abandoned {
        MigrationHistoryPreflight::Abandoned
    } else {
        MigrationHistoryPreflight::Other
    }
}

fn checksum_hex(checksum: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut encoded = String::with_capacity(checksum.len() * 2);
    for byte in checksum {
        write!(&mut encoded, "{byte:02x}").expect("writing to a String cannot fail");
    }
    encoded
}

async fn preflight_migration_history(
    connection: &mut PgConnection,
    migrator: &Migrator,
) -> Result<MigrationHistoryPreflight, PersistenceError> {
    let history_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (\
            SELECT 1 FROM pg_catalog.pg_class class \
            JOIN pg_catalog.pg_namespace namespace ON namespace.oid = class.relnamespace \
            WHERE namespace.nspname = 'linex' \
              AND class.relname = '_sqlx_migrations' \
              AND class.relkind IN ('r', 'p')\
        )",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::MigrationFailed))?;
    if !history_exists {
        return Ok(MigrationHistoryPreflight::CurrentOrEmpty);
    }

    let rows = sqlx::query_as::<_, (i64, bool, String)>(
        "SELECT version, success, pg_catalog.encode(checksum, 'hex') \
         FROM linex._sqlx_migrations ORDER BY installed_on, version",
    )
    .fetch_all(connection)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::MigrationFailed))?;
    Ok(classify_migration_history(migrator, &rows))
}

async fn run_locked_migrations(connection: &mut PgConnection) -> Result<(), PersistenceError> {
    Migrate::lock(&mut *connection)
        .await
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::MigrationFailed))?;

    let mut migrator = embedded_migrator();
    migrator.set_locking(false);
    match preflight_migration_history(connection, &migrator).await? {
        MigrationHistoryPreflight::Abandoned => {
            let _ = Migrate::unlock(&mut *connection).await;
            return Err(PersistenceError::new(
                PersistenceErrorKind::AbandonedMigrationHistory,
            ));
        }
        MigrationHistoryPreflight::CurrentOrEmpty | MigrationHistoryPreflight::Other => {}
    }

    migrator
        .run_direct(None, &mut *connection, false)
        .await
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::MigrationFailed))?;
    Migrate::unlock(connection)
        .await
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::MigrationFailed))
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

        run_locked_migrations(&mut migration_connection).await?;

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

#[cfg(test)]
mod unit {
    use super::*;

    fn current_rows(through: usize) -> Vec<(i64, bool, String)> {
        embedded_migrator()
            .iter()
            .take(through)
            .map(|migration| {
                (
                    migration.version,
                    true,
                    checksum_hex(migration.checksum.as_ref()),
                )
            })
            .collect()
    }

    fn abandoned_rows(through: usize) -> Vec<(i64, bool, String)> {
        ABANDONED_MIGRATION_CHECKSUMS
            .iter()
            .take(through)
            .enumerate()
            .map(|(index, checksum)| {
                (
                    i64::try_from(index + 1).expect("test history is bounded to eight entries"),
                    true,
                    (*checksum).to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn preflight_accepts_empty_and_every_current_prefix() {
        let migrator = embedded_migrator();
        assert_eq!(
            classify_migration_history(&migrator, &[]),
            MigrationHistoryPreflight::CurrentOrEmpty
        );
        for through in 1..=migrator.iter().count() {
            assert_eq!(
                classify_migration_history(&migrator, &current_rows(through)),
                MigrationHistoryPreflight::CurrentOrEmpty
            );
        }
    }

    #[test]
    fn preflight_classifies_only_divergent_exact_abandoned_prefixes() {
        let migrator = embedded_migrator();
        for through in 1..=2 {
            assert_eq!(
                classify_migration_history(&migrator, &abandoned_rows(through)),
                MigrationHistoryPreflight::CurrentOrEmpty
            );
        }
        for through in 3..=8 {
            assert_eq!(
                classify_migration_history(&migrator, &abandoned_rows(through)),
                MigrationHistoryPreflight::Abandoned
            );
        }
    }

    #[test]
    fn preflight_keeps_every_nonexact_history_generic() {
        let migrator = embedded_migrator();
        let mut gap = abandoned_rows(5);
        gap.remove(2);
        let mut reordered = abandoned_rows(5);
        reordered.swap(2, 3);
        let mut failed = abandoned_rows(5);
        failed[3].1 = false;
        let mut mixed = abandoned_rows(5);
        mixed[4] = current_rows(5).remove(4);
        let mut corrupt = abandoned_rows(5);
        corrupt[3].2 = "00".repeat(48);
        let mut newer = abandoned_rows(8);
        newer.push((9, true, "00".repeat(48)));

        for rows in [gap, reordered, failed, mixed, corrupt, newer] {
            assert_eq!(
                classify_migration_history(&migrator, &rows),
                MigrationHistoryPreflight::Other
            );
        }
    }
}
