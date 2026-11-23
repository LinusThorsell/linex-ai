//! Independently captured schema-17 constraints, indexes and column shapes.
use crate::{PersistenceError, PersistenceErrorKind, workflow_catalog::check};
use sqlx::postgres::PgConnection;

const TABLES: &[&str] = &["plane_ingested_deliveries", "plane_ingestion_queue"];
const COLUMNS: &str = "7faa624aefb44c0f0a73dd7fbf88c946a2264fbe67fb133c8a58709681afe01dbfe8efad060db26354ed5900809825d1";
const CONSTRAINTS: &str = "d66eec36b7760eea9b122377809dbf672390980f0367b00f373cda963082128140cf29118ff249d4aa908785d7c0e607";
const INDEXES: &str = "5c41c36a9e09c2303792eae8854b7b5374b0f0159fac56e96e129cc85c72eb3b32ff924cf586dd415cfa1c51072ff3bd";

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
         WHERE c.relnamespace='linex'::regnamespace AND c.relname=ANY($1) ORDER BY c.relname,k.conname",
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
