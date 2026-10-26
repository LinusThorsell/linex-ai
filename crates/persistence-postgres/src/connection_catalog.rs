//! Independent exact schema-9 column, constraint and index contract.
use crate::{PersistenceError, PersistenceErrorKind};
use sha2::{Digest, Sha384};
use sqlx::postgres::PgConnection;
use std::fmt::Write as _;

const TABLES: &[&str] = &[
    "credential_key_references",
    "plane_connection_idempotency",
    "plane_connection_limits",
    "plane_connection_observations",
    "plane_connection_operations",
    "plane_connections",
    "plane_credential_versions",
    "plane_discovered_projects",
];
const COLUMN_DIGEST: &str = "814c7143ae72c0c8111421d300bd2e968b39d99c565f9128e1cb2914e6c9acb0f37655a5651be37ada2ae0ce25f647ba";
const CONSTRAINT_DIGEST: &str = "65db9d3bac0ba0956480a8c0d5b9e296ce125ed886848ef29a3ce97e88ca2895debb629c03b9bd46468f5a9eac1983ba";
const INDEX_DIGEST: &str = "c40668fa19f0a0f8e62ef9e6c69a2d8898e7116ca5d0b72e59152cc1ea5a6a6bcb6e754daa680d7963c014b9b5bc5df2";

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
    let columns=sqlx::query_as::<_,(String,String,String,bool,bool)>("SELECT c.relname,a.attname,pg_catalog.format_type(a.atttypid,a.atttypmod),a.attnotnull,a.atthasdef FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid=a.attrelid WHERE c.relnamespace='linex'::regnamespace AND c.relname=ANY($1) AND a.attnum>0 AND NOT a.attisdropped ORDER BY c.relname,a.attnum").bind(TABLES).fetch_all(&mut *connection).await.map_err(|_|failure())?;
    check(&columns, COLUMN_DIGEST)?;
    let constraints=sqlx::query_as::<_,(String,String,String)>("SELECT c.relname,k.conname,pg_catalog.pg_get_constraintdef(k.oid) FROM pg_catalog.pg_constraint k JOIN pg_catalog.pg_class c ON c.oid=k.conrelid WHERE c.relnamespace='linex'::regnamespace AND (c.relname=ANY($1) OR (c.relname='audit_events' AND k.conname IN ('audit_events_target_known','audit_events_target_consistent'))) ORDER BY c.relname,k.conname").bind(TABLES).fetch_all(&mut *connection).await.map_err(|_|failure())?;
    check(&constraints, CONSTRAINT_DIGEST)?;
    let indexes=sqlx::query_as::<_,(String,String)>("SELECT c.relname,pg_catalog.pg_get_indexdef(i.indexrelid) FROM pg_catalog.pg_index i JOIN pg_catalog.pg_class c ON c.oid=i.indrelid WHERE c.relnamespace='linex'::regnamespace AND c.relname=ANY($1) ORDER BY c.relname,pg_catalog.pg_get_indexdef(i.indexrelid)").bind(TABLES).fetch_all(connection).await.map_err(|_|failure())?;
    check(&indexes, INDEX_DIGEST)
}
