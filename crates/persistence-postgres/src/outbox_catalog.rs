//! Independently captured schema-20 outbox and reconciliation catalogs.
use crate::{PersistenceError, PersistenceErrorKind, workflow_catalog::check};
use sqlx::postgres::PgConnection;

const TABLES: &[&str] = &[
    "provider_effects",
    "provider_effect_attempts",
    "provider_effect_dispatch",
    "provider_reconciliation",
    "provider_reconciliation_dispatch",
];
const COLUMNS: &str = "cbd2b4c585e7f23a6bf693df561ce35308b8fa9512dd032b8524c039fa58d4bf7ab195edfb93608cc8f22d889850b1e3";
const CONSTRAINTS: &str = "5d5ca23275f51b152a9d33e661d892d1784c53d55bdcfab77b98fb83aa19e26db608c727d08566af42e1523e57cda3a3";
const INDEXES: &str = "bcc670a0d3b97f61338b7e9c9c66ff8a050b2ec38546341ba0b64e96b9e7fc049a89f4b37d5c9ca04bb1f95f078229a7";

fn unavailable(_: sqlx::Error) -> PersistenceError {
    PersistenceError::new(PersistenceErrorKind::InsecureStructure)
}

pub(crate) async fn verify(connection: &mut PgConnection) -> Result<(), PersistenceError> {
    let columns = sqlx::query_as::<_, (String, String, String, bool, bool, String, Option<String>)>(
        "SELECT c.relname,a.attname,pg_catalog.format_type(a.atttypid,a.atttypmod),a.attnotnull,
                a.atthasdef,a.attgenerated::text,pg_catalog.pg_get_expr(d.adbin,d.adrelid)
         FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid=a.attrelid
         LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid=c.oid AND d.adnum=a.attnum
         WHERE c.relnamespace='linex'::regnamespace AND c.relname=ANY($1)
           AND a.attnum>0 AND NOT a.attisdropped ORDER BY c.relname,a.attnum",
    )
    .bind(TABLES).fetch_all(&mut *connection).await.map_err(unavailable)?;
    check(&columns, COLUMNS)?;
    let constraints = sqlx::query_as::<_, (String, String, String)>(
        "SELECT c.relname,k.conname,pg_catalog.pg_get_constraintdef(k.oid)
         FROM pg_catalog.pg_constraint k JOIN pg_catalog.pg_class c ON c.oid=k.conrelid
         WHERE c.relnamespace='linex'::regnamespace AND (c.relname=ANY($1) OR (c.relname='audit_events' AND k.conname='audit_events_outbox_decision'))
         ORDER BY c.relname,k.conname",
    )
    .bind(TABLES).fetch_all(&mut *connection).await.map_err(unavailable)?;
    check(&constraints, CONSTRAINTS)?;
    let indexes = sqlx::query_as::<_, (String, String)>(
        "SELECT c.relname,pg_catalog.pg_get_indexdef(i.indexrelid)
         FROM pg_catalog.pg_index i JOIN pg_catalog.pg_class c ON c.oid=i.indrelid
         WHERE c.relnamespace='linex'::regnamespace AND c.relname=ANY($1)
         ORDER BY c.relname,pg_catalog.pg_get_indexdef(i.indexrelid)",
    )
    .bind(TABLES)
    .fetch_all(connection)
    .await
    .map_err(unavailable)?;
    check(&indexes, INDEXES)
}
