//! Independent exact workflow column, constraint and index contract.
use crate::{PersistenceError, PersistenceErrorKind};
use sha2::{Digest, Sha384};
use sqlx::postgres::PgConnection;
use std::fmt::Write as _;

const TABLES: &[&str] = &[
    "provider_delivery_identities",
    "tasks",
    "task_sync_health",
    "task_deliveries",
    "task_commands",
    "task_events",
    "executions",
    "execution_snapshots",
    "execution_snapshot_items",
    "execution_assignments",
    "execution_events",
    "execution_runtime",
    "execution_stage_results",
    "execution_results",
    "execution_corrections",
];
const COLUMN_DIGEST: &str = "4fce5234a747ad360edb7e1fbeb8c6659a03714454cc7c65534b684e125f84a70337e3a4c4a3e0fc976779759566c9b0";
const CONSTRAINT_DIGEST: &str = "8c3127b4a001b6012dfd56c2f3d2edce47fb20060afd365f61f6b480edcded3642603e073b2ee58d74e481ae578b96c4";
const INDEX_DIGEST: &str = "3f31dbc55939d02b4e02afd4fcd569c38b78b68a901e0f7fe3eb11166b84b510f935cfcbfc9d2793d1bbbe8821f743c0";

fn failure() -> PersistenceError {
    PersistenceError::new(PersistenceErrorKind::InsecureStructure)
}
pub(crate) fn check(value: &impl serde::Serialize, expected: &str) -> Result<(), PersistenceError> {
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
    let columns=sqlx::query_as::<_,(String,String,String,bool,bool,String,Option<String>)>("SELECT c.relname,a.attname,pg_catalog.format_type(a.atttypid,a.atttypmod),a.attnotnull,a.atthasdef,a.attgenerated::text,pg_catalog.pg_get_expr(d.adbin,d.adrelid) FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid=a.attrelid LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid=c.oid AND d.adnum=a.attnum WHERE c.relnamespace='linex'::regnamespace AND c.relname=ANY($1) AND a.attnum>0 AND NOT a.attisdropped ORDER BY c.relname,a.attnum").bind(TABLES).fetch_all(&mut *connection).await.map_err(|_|failure())?;
    check(&columns, COLUMN_DIGEST)?;
    let constraints=sqlx::query_as::<_,(String,String,String)>("SELECT c.relname,k.conname,pg_catalog.pg_get_constraintdef(k.oid) FROM pg_catalog.pg_constraint k JOIN pg_catalog.pg_class c ON c.oid=k.conrelid WHERE c.relnamespace='linex'::regnamespace AND (c.relname=ANY($1) OR (c.relname='audit_events' AND k.conname='audit_events_project_action_consistent')) ORDER BY c.relname,k.conname").bind(TABLES).fetch_all(&mut *connection).await.map_err(|_|failure())?;
    check(&constraints, CONSTRAINT_DIGEST)?;
    let indexes=sqlx::query_as::<_,(String,String)>("SELECT c.relname,pg_catalog.pg_get_indexdef(i.indexrelid) FROM pg_catalog.pg_index i JOIN pg_catalog.pg_class c ON c.oid=i.indrelid WHERE c.relnamespace='linex'::regnamespace AND c.relname=ANY($1) ORDER BY c.relname,pg_catalog.pg_get_indexdef(i.indexrelid)").bind(TABLES).fetch_all(connection).await.map_err(|_|failure())?;
    check(&indexes, INDEX_DIGEST)
}
