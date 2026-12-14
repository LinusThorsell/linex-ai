//! Independent GitHub App, discovery, and audit catalog contracts.
use crate::{PersistenceError, PersistenceErrorKind};
use sha2::{Digest, Sha384};
use sqlx::postgres::PgConnection;
use std::fmt::Write as _;

const TABLES: &[&str] = &[
    "github_app_user_budgets",
    "github_connection_idempotency",
    "github_connection_observations",
    "github_connection_operations",
    "github_connections",
    "github_installation_budgets",
    "github_installation_routes",
    "github_lifecycle_deliveries",
    "github_lifecycle_repository_removals",
    "github_permission_observations",
    "github_repositories",
    "github_repository_selections",
];
const COLUMN_DIGEST: &str = "548df2a5a5450ba8bb07d2c2ec0cee3cee371b4828f6f74d69bede698d3b52ad532ae220e8544d4e6ff273f0751c17d7";
const CONSTRAINT_DIGEST: &str = "02cda01fa137af05f3e86aab8fef02b17f327f767953fc19c37fbe43a29cfe4b4ebb0a1fe1162d2f4ef9128d4037b965";
const INDEX_DIGEST: &str = "c4a6be2aa4b3da745b2e7bec81015c0cab6e6d1d9d285e3982368490b162eacbe51f5eedc6ee81cd1234d890590ce372";
const DISCOVERY_TABLES: &[&str] = &[
    "github_installation_candidates",
    "github_installation_discoveries",
];
const DISCOVERY_DIGESTS: [&str; 3] = [
    "3dc58ca4b5f8b02f0cbcdbd0afc35b76271612a80acbabb0211ff0c774836c3b32bf777b0e53f27003b9a79285093be7",
    "486a102f288bc72198ea9d5003898fbb2274f6b9cc2895da7896b191cf65a199e9b50a7a0a03cf91971372630b2f3de2",
    "66e7c2b3501feb407164ea18638cb2b353bf88a7091f7e73e5ea30f85cde62a5d60558c9c921a9168979c76d3b6038de",
];

fn failure() -> PersistenceError {
    PersistenceError::new(PersistenceErrorKind::InsecureStructure)
}
fn check(value: &impl serde::Serialize, expected: &str) -> Result<(), PersistenceError> {
    let bytes = serde_json::to_vec(value).map_err(|_| failure())?;
    let digest = Sha384::digest(bytes);
    let mut hex = String::new();
    for byte in digest {
        write!(&mut hex, "{byte:02x}").map_err(|_| failure())?;
    }
    if hex != expected {
        return Err(failure());
    }
    Ok(())
}
pub(crate) async fn verify(connection: &mut PgConnection) -> Result<(), PersistenceError> {
    verify_tables(
        connection,
        TABLES,
        true,
        [COLUMN_DIGEST, CONSTRAINT_DIGEST, INDEX_DIGEST],
    )
    .await?;
    verify_tables(connection, DISCOVERY_TABLES, false, DISCOVERY_DIGESTS).await
}

async fn verify_tables(
    connection: &mut PgConnection,
    tables: &[&str],
    include_audit: bool,
    [columns_digest, constraints_digest, indexes_digest]: [&str; 3],
) -> Result<(), PersistenceError> {
    let columns=sqlx::query_as::<_,(String,String,String,bool,bool)>("SELECT c.relname,a.attname,pg_catalog.format_type(a.atttypid,a.atttypmod),a.attnotnull,a.atthasdef FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid=a.attrelid WHERE c.relnamespace='linex'::regnamespace AND (c.relname=ANY($1) OR ($2 AND c.relname='audit_events')) AND a.attnum>0 AND NOT a.attisdropped ORDER BY c.relname,a.attnum").bind(tables).bind(include_audit).fetch_all(&mut *connection).await.map_err(|_|failure())?;
    check(&columns, columns_digest)?;
    let constraints=sqlx::query_as::<_,(String,String,String)>("SELECT c.relname,k.conname,pg_catalog.pg_get_constraintdef(k.oid) FROM pg_catalog.pg_constraint k JOIN pg_catalog.pg_class c ON c.oid=k.conrelid WHERE c.relnamespace='linex'::regnamespace AND (c.relname=ANY($1) OR ($2 AND c.relname='audit_events' AND k.conname='audit_events_actor_known')) ORDER BY c.relname,k.conname").bind(tables).bind(include_audit).fetch_all(&mut *connection).await.map_err(|_|failure())?;
    check(&constraints, constraints_digest)?;
    let indexes=sqlx::query_as::<_,(String,String)>("SELECT c.relname,pg_catalog.pg_get_indexdef(i.indexrelid) FROM pg_catalog.pg_index i JOIN pg_catalog.pg_class c ON c.oid=i.indrelid WHERE c.relnamespace='linex'::regnamespace AND c.relname=ANY($1) ORDER BY c.relname,pg_catalog.pg_get_indexdef(i.indexrelid)").bind(tables).fetch_all(connection).await.map_err(|_|failure())?;
    check(&indexes, indexes_digest)
}
