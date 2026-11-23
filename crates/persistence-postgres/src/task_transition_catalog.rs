//! Independently captured schema-19 task transition and job constraints, indexes and column shapes.
use crate::{PersistenceError, PersistenceErrorKind, workflow_catalog::check};
use sqlx::postgres::PgConnection;

const TABLES: &[&str] = &[
    "task_git_observations",
    "task_job_dispatch",
    "task_jobs",
    "task_transition_intents",
];
const COLUMNS: &str = "7b14a1446fa9d7e3843709609d84f6a165e3a815455ccd78c4fc8e2d6a75bb8815c59b8bbb5428fbcbeea170a81ef3a4";
const CONSTRAINTS: &str = "8d91bbb3759e3d8a6fafa4517dd20f14cbe86d0be1effe1c7c122691cb3510598aca3275cec753dd7183219cd42847c5";
const INDEXES: &str = "347c75d301bcd85f54eaad81673e45644b4032fe5a1308348197f6e103b4a401bf6dc188be52625cfbc70d9e2f714f24";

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
