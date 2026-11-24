//! Verified installation routing followed by separately scoped invalidation.
use super::{BoxFuture, Page, PostgresPersistence, TenancyFailure, Tx, internal, unavailable};
use crate::connections::context_error;
use crate::context::{begin_github_lifecycle, begin_github_routes};
use linex_application::git_connections::lifecycle::{
    GitInvalidation, GitLifecycleRepository, GitLifecycleRoute, GitLifecycleScope,
    VerifiedGitLifecycle,
};
use linex_application::ports::providers::InstallationChange;
use linex_domain::{AuditEventId, OrganizationId, ProviderConnectionId};
use sqlx::Row;

pub(crate) const ROUTE_QUERY: &str = "SELECT organization_id,connection_id FROM linex.github_installation_routes WHERE app_id=$1 AND installation_id=$2 AND ($3::uuid IS NULL OR (organization_id,connection_id)>($3,$4)) ORDER BY organization_id,connection_id LIMIT 101";

impl GitLifecycleRepository for PostgresPersistence {
    fn routes<'a>(
        &'a self,
        o: &'a VerifiedGitLifecycle,
        after: Option<GitLifecycleRoute>,
    ) -> BoxFuture<'a, Result<Page<GitLifecycleRoute>, TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin_github_routes(&self.pool, o)
                .await
                .map_err(context_error)?;
            let rows = sqlx::query(ROUTE_QUERY)
                .bind(o.app_id())
                .bind(o.installation_id())
                .bind(after.map(|r| r.organization_id.as_uuid()))
                .bind(after.map(|r| r.connection_id.as_uuid()))
                .fetch_all(&mut *tx)
                .await
                .map_err(unavailable)?;
            let has_more = rows.len() > 100;
            let items = rows
                .into_iter()
                .take(100)
                .map(|row| {
                    Ok(GitLifecycleRoute {
                        organization_id: OrganizationId::from_uuid(
                            row.try_get("organization_id").map_err(internal)?,
                        )
                        .map_err(internal)?,
                        connection_id: ProviderConnectionId::from_uuid(
                            row.try_get("connection_id").map_err(internal)?,
                        )
                        .map_err(internal)?,
                    })
                })
                .collect::<Result<_, TenancyFailure>>()?;
            tx.commit().await.map_err(unavailable)?;
            Ok(Page { items, has_more })
        })
    }
    fn apply(
        &self,
        scope: GitLifecycleScope,
        decision: GitInvalidation,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(apply(self, scope, decision))
    }
}
fn change_kind(change: &InstallationChange) -> &'static str {
    match change {
        InstallationChange::Removed => "removed",
        InstallationChange::Suspended => "suspended",
        InstallationChange::RequiresVerification => "verification_required",
        InstallationChange::RepositorySelectionInvalid => "selection_invalid",
        InstallationChange::RepositoriesRemoved(_) => "repositories_removed",
    }
}
async fn apply(
    p: &PostgresPersistence,
    s: GitLifecycleScope,
    decision: GitInvalidation,
) -> Result<(), TenancyFailure> {
    let mut tx = begin_github_lifecycle(&p.pool, &s)
        .await
        .map_err(context_error)?;
    let route = s.route();
    let o = s.observation();
    let org = route.organization_id.as_uuid();
    let c = route.connection_id.as_uuid();
    // Match the ordinary organization-before-connection lock order, even when
    // the organization is suspended. This context cannot mutate its lifecycle.
    sqlx::query("SELECT id FROM linex.organizations WHERE id=$1 FOR UPDATE")
        .bind(org)
        .fetch_optional(&mut *tx)
        .await
        .map_err(unavailable)?
        .ok_or(TenancyFailure::NotFound)?;
    let parent=sqlx::query("SELECT account_id,state FROM linex.github_connections WHERE organization_id=$1 AND id=$2 AND app_id=$3 AND installation_id=$4 FOR UPDATE")
        .bind(org).bind(c).bind(o.app_id()).bind(o.installation_id()).fetch_optional(&mut *tx).await.map_err(unavailable)?.ok_or(TenancyFailure::NotFound)?;
    if parent
        .try_get::<Option<i64>, _>("account_id")
        .map_err(internal)?
        .is_none_or(|id| id != o.account_id())
    {
        return Err(TenancyFailure::Forbidden);
    }
    let prior=sqlx::query_scalar::<_,Vec<u8>>("SELECT payload_hash FROM linex.github_lifecycle_deliveries WHERE organization_id=$1 AND connection_id=$2 AND delivery_id=$3")
        .bind(org).bind(c).bind(o.event().delivery_id.as_str()).fetch_optional(&mut *tx).await.map_err(unavailable)?;
    if let Some(hash) = prior {
        if hash != o.payload_hash() {
            return Err(TenancyFailure::InvalidInput);
        }
        tx.commit().await.map_err(unavailable)?;
        return Ok(());
    }
    sqlx::query("INSERT INTO linex.github_lifecycle_deliveries (organization_id,connection_id,delivery_id,payload_hash,change_kind,observed_at) VALUES ($1,$2,$3,$4,$5,clock_timestamp())")
        .bind(org).bind(c).bind(o.event().delivery_id.as_str()).bind(o.payload_hash().as_slice()).bind(change_kind(&o.event().change)).execute(&mut *tx).await.map_err(unavailable)?;
    if let GitInvalidation::Repositories(ids) = &decision {
        sqlx::query("INSERT INTO linex.github_lifecycle_repository_removals (organization_id,connection_id,delivery_id,repository_id) SELECT $1,$2,$3,UNNEST($4::bigint[])")
            .bind(org).bind(c).bind(o.event().delivery_id.as_str()).bind(ids).execute(&mut *tx).await.map_err(unavailable)?;
    }
    if parent.try_get::<&str, _>("state").map_err(internal)? != "removed" {
        invalidate(&mut tx, &s, &decision).await?;
    }
    sqlx::query("INSERT INTO linex.audit_events (id,actor_type,actor_user_id,actor_system,effective_scope,organization_id,action,target_type,target_id,after_state,correlation_id,occurred_at) VALUES ($1,'system',NULL,'manager','organization',$2,'github.connection.lifecycle','provider_connection',$3,$4::jsonb,$5,clock_timestamp())")
        .bind(AuditEventId::generate().as_uuid()).bind(org).bind(c).bind(serde_json::json!({"change":change_kind(&o.event().change),"delivery_id":o.event().delivery_id.as_str()}).to_string()).bind(o.correlation_id().as_uuid()).execute(&mut *tx).await.map_err(unavailable)?;
    tx.commit().await.map_err(unavailable)
}
async fn invalidate(
    tx: &mut Tx<'_>,
    s: &GitLifecycleScope,
    decision: &GitInvalidation,
) -> Result<(), TenancyFailure> {
    let org = s.route().organization_id.as_uuid();
    let c = s.route().connection_id.as_uuid();
    let ids = match decision {
        GitInvalidation::ObserveOnly => return Ok(()),
        GitInvalidation::Installation => None,
        GitInvalidation::Repositories(ids) => Some(ids),
    };
    sqlx::query("UPDATE linex.github_repositories SET health='removed',invalidated_at=clock_timestamp() WHERE organization_id=$1 AND connection_id=$2 AND ($3::bigint[] IS NULL OR external_id=ANY($3))")
        .bind(org).bind(c).bind(ids).execute(&mut **tx).await.map_err(unavailable)?;
    // An in-flight authorization could otherwise reintroduce a removed mapping.
    sqlx::query("UPDATE linex.github_connection_operations SET state='canceled',health='verification_required',fence=fence+1,lease_until=NULL,retry_at=NULL,finished_at=clock_timestamp(),algorithm=NULL,key_version=NULL,nonce=NULL,ciphertext=NULL WHERE organization_id=$1 AND connection_id=$2 AND state IN ('pending','running') AND ($3::bigint[] IS NULL OR kind='authorize' OR repository_id=ANY($3))")
        .bind(org).bind(c).bind(ids).execute(&mut **tx).await.map_err(unavailable)?;
    if matches!(decision, GitInvalidation::Installation) {
        sqlx::query("UPDATE linex.github_connections SET state='invalid',revision=revision+1,generation=generation+1 WHERE organization_id=$1 AND id=$2")
            .bind(org).bind(c).execute(&mut **tx).await.map_err(unavailable)?;
    }
    super::invalidate_task_git_bindings(
        tx,
        s.route().organization_id,
        s.route().connection_id,
        ids.map(Vec::as_slice),
    )
    .await
}
