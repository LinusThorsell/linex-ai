//! Representative-scale plans and exact expired-key replacement, using only the
//! harness-owned offline fixture for data volume and database-time expiry.
use super::*;
use std::fmt::Write as _;
pub(super) async fn expired_key(
    p: &PostgresPersistence,
    g: Grant,
    migration: &str,
    prior: ConnectionOperationId,
) -> ConnectionOperationId {
    let org = g.scope().organization_id();
    let project = g.scope().project_id().unwrap();
    let mut c = migration_connection(migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.project_setup_idempotency DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("INSERT INTO linex.project_setup_idempotency(organization_id,project_id,actor_user_id,key_digest,fingerprint,operation_id,expires_at) SELECT organization_id,project_id,actor_user_id,decode(md5(n::text)||md5('setup-backlog'||n::text),'hex'),fingerprint,operation_id,clock_timestamp()-interval '1 second' FROM linex.project_setup_idempotency CROSS JOIN generate_series(1,1001)n WHERE organization_id=$1 AND project_id=$2 AND actor_user_id=$3 AND key_digest=$4")
        .bind(org.as_uuid()).bind(project.as_uuid()).bind(g.actor_user_id().as_uuid()).bind(test_idempotency(14).key_hash.as_slice()).execute(&mut *tx).await.unwrap();
    sqlx::query("UPDATE linex.project_setup_idempotency SET expires_at=clock_timestamp()-interval '1 second' WHERE organization_id=$1 AND project_id=$2 AND actor_user_id=$3 AND key_digest=$4")
        .bind(org.as_uuid()).bind(project.as_uuid()).bind(g.actor_user_id().as_uuid()).bind(test_idempotency(14).key_hash.as_slice()).execute(&mut *tx).await.unwrap();
    tx.execute("ALTER TABLE linex.project_setup_idempotency ENABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    secret(p, g, 77).await;
    let replacement = start(p, g, 14).await;
    assert_ne!(replacement.id, prior);
    replacement.id
}
pub(super) async fn plans(
    p: &PostgresPersistence,
    g: Grant,
    migration: &str,
    operation: ConnectionOperationId,
) {
    let org = g.scope().organization_id();
    let project = g.scope().project_id().unwrap();
    let hash: [u8; 32] = Sha256::digest(
        ProjectWebhookRepository::webhook(p, g)
            .await
            .unwrap()
            .locator
            .unwrap()
            .bytes(),
    )
    .into();
    let mut c = migration_connection(migration).await;
    let mut tx = c.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.project_setup_operations DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.projects DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.project_webhooks DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.project_webhook_routes DISABLE ROW LEVEL SECURITY").await.unwrap();
    sqlx::query("INSERT INTO linex.project_setup_operations(id,organization_id,project_id,number,actor_user_id,administrative_reason,project_revision,settings_id,plane_connection_id,plane_connection_revision,plane_credential_version,github_connection_id,github_connection_revision,github_repository_observation,webhook_secret_version,state,fence,attempts,created_at,finished_at) SELECT uuidv7(),organization_id,project_id,number+n,actor_user_id,administrative_reason,project_revision,settings_id,plane_connection_id,plane_connection_revision,plane_credential_version,github_connection_id,github_connection_revision,github_repository_observation,webhook_secret_version,'canceled',0,0,clock_timestamp()-interval '1 day',clock_timestamp() FROM linex.project_setup_operations CROSS JOIN generate_series(1,1000)n WHERE id=$1")
        .bind(operation.as_uuid()).execute(&mut *tx).await.unwrap();
    sqlx::query("WITH projects AS (INSERT INTO linex.projects(id,organization_id,created_by_user_id,created_at,display_name,lifecycle_state,revision,updated_at,grant_generation) SELECT uuidv7(),$1,$2,clock_timestamp(),'Setup plan fixture','draft',1,clock_timestamp(),1 FROM generate_series(1,1000) RETURNING id,organization_id), hooks AS (INSERT INTO linex.project_webhooks(project_id,organization_id,callback_locator,current_version_id,secret_number,updated_at) SELECT id,organization_id,decode(md5(id::text)||md5('locator'||id::text),'hex'),NULL,0,clock_timestamp() FROM projects RETURNING project_id,organization_id) INSERT INTO linex.project_webhook_routes(locator_hash,organization_id,project_id) SELECT decode(md5(project_id::text)||md5('route'||project_id::text),'hex'),organization_id,project_id FROM hooks")
        .bind(org.as_uuid()).bind(g.actor_user_id().as_uuid()).execute(&mut *tx).await.unwrap();
    tx.execute("SET CONSTRAINTS ALL IMMEDIATE; ALTER TABLE linex.project_setup_operations ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.projects ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.project_webhooks ENABLE ROW LEVEL SECURITY; ALTER TABLE linex.project_webhook_routes ENABLE ROW LEVEL SECURITY; ANALYZE linex.project_setup_operations; ANALYZE linex.projects; ANALYZE linex.project_webhook_routes").await.unwrap();
    tx.commit().await.unwrap();
    let mut tx = crate::context::begin_active_tenant(&p.pool, g.tenant_context())
        .await
        .unwrap();
    sqlx::query("SELECT set_config('linex.project_configuration_id',$1,true)")
        .bind(project.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    let plan=sqlx::query_scalar::<_,String>("EXPLAIN (COSTS OFF) SELECT *,clock_timestamp() AS observed_now FROM linex.project_setup_operations WHERE organization_id=$1 AND project_id=$2 ORDER BY number DESC LIMIT 1").bind(org.as_uuid()).bind(project.as_uuid()).fetch_all(&mut *tx).await.unwrap().join("\n");
    assert!(
        plan.contains("Index Scan Backward")
            && plan.contains("project_setup_operations")
            && plan.contains("organization_id =")
            && plan.contains("project_id ="),
        "{plan}"
    );
    tx.rollback().await.unwrap();
    let hash_hex = hash.iter().fold(String::new(), |mut hex, b| {
        write!(hex, "{b:02x}").unwrap();
        hex
    });
    let mut tx =
        crate::context::begin_plane_setup_route(&p.pool, &hash_hex, CorrelationId::generate())
            .await
            .unwrap();
    let plan=sqlx::query_scalar::<_,String>("EXPLAIN (COSTS OFF) SELECT organization_id,project_id FROM linex.project_webhook_routes WHERE locator_hash=$1").bind(hash.as_slice()).fetch_all(&mut *tx).await.unwrap().join("\n");
    assert!(
        plan.contains("project_webhook_routes_pkey") && plan.contains("Index Cond:"),
        "{plan}"
    );
    tx.rollback().await.unwrap();
}
