//! Independently captured schema-18 task transition constraints, indexes and column shapes.
use crate::{PersistenceError, PersistenceErrorKind, workflow_catalog::check};
use sqlx::postgres::PgConnection;

const TABLES: &[&str] = &["task_git_observations", "task_transition_intents"];
const COLUMNS: &str = "f5935316b7a2360aab26f288424b5ab92f0f60512892c39afc2948d74cf04553ee85891c87c3d3d04c1059247790c4e7";
const CONSTRAINTS: &str = "5d40c6da322d037fa66666b4b5331eb968c538ed32e27ff0776433a34d0a4b4308f09dbf93675cfcd42b0000fe229af5";
const INDEXES: &str = "347f07ebdec9ddd13ac2fe53017243415f3a2ab05aaacac8cfff07685692b042fb25979f77e08e4276df56117c6635c4";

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
