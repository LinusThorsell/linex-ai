//! Exact column, constraint and index contract for execution credentials.
use crate::workflow_catalog::check;
use crate::{PersistenceError, PersistenceErrorKind};
use sqlx::postgres::PgConnection;

const TABLES: &[&str] = &[
    "codex_credential_versions",
    "codex_credential_heads",
    "codex_refresh_current",
    "codex_use_state",
    "codex_execution_uses",
    "codex_queue_reconciliation",
];
const COLUMN_DIGEST: &str = "6f27160dcebc9f705fccc4fe055bb3e208cabdf258ae3b02ff1550a5f6bbc721ecce02bf9a1b48d6de29989e84a3597c";
const CONSTRAINT_DIGEST: &str = "742cb603f3402992826251d18f50f02c1d8c86fe7559a2251c9e986880175d941c0d48a5da76695d86e8e5a12f4e8101";
const INDEX_DIGEST: &str = "3b76cd77098500f6d21e4f78e4163cfa6871b8f4bfe2b29e3218739ea9ae0a1b1bce79fbce139c68645841a2b1d6e74d";

fn failure() -> PersistenceError {
    PersistenceError::new(PersistenceErrorKind::InsecureStructure)
}
pub(crate) async fn verify(connection: &mut PgConnection) -> Result<(), PersistenceError> {
    let columns=sqlx::query_as::<_,(String,String,String,bool,bool,String,Option<String>)>("SELECT c.relname,a.attname,pg_catalog.format_type(a.atttypid,a.atttypmod),a.attnotnull,a.atthasdef,a.attgenerated::text,pg_catalog.pg_get_expr(d.adbin,d.adrelid) FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid=a.attrelid LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid=c.oid AND d.adnum=a.attnum WHERE c.relnamespace='linex'::regnamespace AND c.relname=ANY($1) AND a.attnum>0 AND NOT a.attisdropped ORDER BY c.relname,a.attnum").bind(TABLES).fetch_all(&mut *connection).await.map_err(|_|failure())?;
    check(&columns, COLUMN_DIGEST)?;
    let constraints=sqlx::query_as::<_,(String,String,String)>("SELECT c.relname,k.conname,pg_catalog.pg_get_constraintdef(k.oid) FROM pg_catalog.pg_constraint k JOIN pg_catalog.pg_class c ON c.oid=k.conrelid WHERE c.relnamespace='linex'::regnamespace AND (c.relname=ANY($1)) ORDER BY c.relname,k.conname").bind(TABLES).fetch_all(&mut *connection).await.map_err(|_|failure())?;
    check(&constraints, CONSTRAINT_DIGEST)?;
    let indexes=sqlx::query_as::<_,(String,String)>("SELECT c.relname,pg_catalog.pg_get_indexdef(i.indexrelid) FROM pg_catalog.pg_index i JOIN pg_catalog.pg_class c ON c.oid=i.indrelid WHERE c.relnamespace='linex'::regnamespace AND c.relname=ANY($1) ORDER BY c.relname,pg_catalog.pg_get_indexdef(i.indexrelid)").bind(TABLES).fetch_all(connection).await.map_err(|_|failure())?;
    check(&indexes, INDEX_DIGEST)
}
