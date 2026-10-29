//! Independent exact schema-13 settings column, constraint and index contract.
use crate::{PersistenceError, PersistenceErrorKind};
use sha2::{Digest, Sha384};
use sqlx::postgres::PgConnection;
use std::fmt::Write as _;

const TABLES: &[&str] = &["project_settings_revisions", "project_settings_heads"];
const COLUMN_DIGEST: &str = "c2fc2cfe3117c2e738f7c36efae9b5c93ca36d5c4c3b8e8fb521f2658b0ae72c5d700f762952768545707fa575e12955";
const CONSTRAINT_DIGEST: &str = "394ec0486cd4275845d393be2cdc4f43c508958a5b0f30da28ca221a713e1e4c35d86435e77d81db7c2c8b0899a5fb5e";
const INDEX_DIGEST: &str = "d3ecf5080b4fbd40ca815f517023491307023c69b368d5545facfa993c272e34f9c28159e7cfc0dd06955d0c4c8d4f0b";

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
    let columns=sqlx::query_as::<_,(String,String,String,bool,bool,String,Option<String>)>("SELECT c.relname,a.attname,pg_catalog.format_type(a.atttypid,a.atttypmod),a.attnotnull,a.atthasdef,a.attgenerated::text,pg_catalog.pg_get_expr(d.adbin,d.adrelid) FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_class c ON c.oid=a.attrelid LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid=c.oid AND d.adnum=a.attnum WHERE c.relnamespace='linex'::regnamespace AND c.relname=ANY($1) AND a.attnum>0 AND NOT a.attisdropped ORDER BY c.relname,a.attnum").bind(TABLES).fetch_all(&mut *connection).await.map_err(|_|failure())?;
    check(&columns, COLUMN_DIGEST)?;
    let constraints=sqlx::query_as::<_,(String,String,String)>("SELECT c.relname,k.conname,pg_catalog.pg_get_constraintdef(k.oid) FROM pg_catalog.pg_constraint k JOIN pg_catalog.pg_class c ON c.oid=k.conrelid WHERE c.relnamespace='linex'::regnamespace AND (c.relname=ANY($1) OR (c.relname='audit_events' AND k.conname='audit_events_project_action_consistent')) ORDER BY c.relname,k.conname").bind(TABLES).fetch_all(&mut *connection).await.map_err(|_|failure())?;
    check(&constraints, CONSTRAINT_DIGEST)?;
    let indexes=sqlx::query_as::<_,(String,String)>("SELECT c.relname,pg_catalog.pg_get_indexdef(i.indexrelid) FROM pg_catalog.pg_index i JOIN pg_catalog.pg_class c ON c.oid=i.indrelid WHERE c.relnamespace='linex'::regnamespace AND c.relname=ANY($1) ORDER BY c.relname,pg_catalog.pg_get_indexdef(i.indexrelid)").bind(TABLES).fetch_all(connection).await.map_err(|_|failure())?;
    check(&indexes, INDEX_DIGEST)
}
