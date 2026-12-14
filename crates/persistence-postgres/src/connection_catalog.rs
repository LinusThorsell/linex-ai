//! Independent exact schema-9 column, constraint and index contract.
use crate::{PersistenceError, PersistenceErrorKind};
use sha2::{Digest, Sha384};
use sqlx::postgres::PgConnection;
use std::fmt::Write as _;

const TABLES: &[&str] = &[
    "credential_key_references",
    "credential_key_rotations",
    "credential_key_write_gate",
    "plane_connection_idempotency",
    "plane_connection_limits",
    "plane_connection_observations",
    "plane_connection_operations",
    "plane_connections",
    "plane_credential_versions",
    "plane_discovered_projects",
];
const COLUMN_DIGEST: &str = "e47f0584ae69bdb0db4babf67aa712338e7f9be57bd7a77f3eac3a8a947b96f0f45a00be90ffee9623f04cb1001c1e4e";
const CONSTRAINT_DIGEST: &str = "8c163629ee3a1f2567f347e36f66a921b919cc139c9036f34e4af873856e7251535a7ed83e8ce58e2ba3849d83e94a34";
const INDEX_DIGEST: &str = "f0c93ef7d5e911f9af21a74d20bd5508031569214190c9ca7d8dfbe5f81c46641165080e64fff2ebbbacdfd5305bac96";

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
