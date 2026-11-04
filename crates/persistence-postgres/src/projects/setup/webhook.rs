use super::failure;
use crate::PostgresPersistence;
use crate::projects::{Access, Tx, audit, begin, load, summary};
use linex_application::{
    AuthorizationGrant, BoxFuture, ConfigureProjectSettings, PlatformAdminContext, TenancyFailure,
    project_setup::webhook::{
        CallbackLocator, PlatformProjectWebhookRepository, ProjectWebhookConfiguration,
        ProjectWebhookRepository, ReplaceProjectWebhook,
    },
};
use linex_domain::{AdministrativeReason, OrganizationId, ProjectId, Revision, UtcTimestamp};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::Row;

fn db(_: sqlx::Error) -> TenancyFailure {
    TenancyFailure::Unavailable
}
fn invalid<T>(_: T) -> TenancyFailure {
    TenancyFailure::Internal
}
pub(super) async fn metadata(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    project: ProjectId,
    revision: Revision,
) -> Result<ProjectWebhookConfiguration, TenancyFailure> {
    let row=sqlx::query("SELECT callback_locator,secret_number,updated_at,(SELECT max(received_at) FROM linex.project_webhook_receipts r WHERE r.organization_id=h.organization_id AND r.project_id=h.project_id AND r.secret_version_id=h.current_version_id AND r.project_revision=$3) AS last_authenticated_at FROM linex.project_webhooks h WHERE organization_id=$1 AND project_id=$2")
        .bind(org.as_uuid()).bind(project.as_uuid()).bind(revision.get()).fetch_optional(&mut **tx).await.map_err(db)?;
    let mut config = ProjectWebhookConfiguration {
        project_revision: revision,
        locator: None,
        secret_number: None,
        replaced_at: None,
        last_authenticated_at: None,
    };
    if let Some(row) = row {
        let bytes: Vec<u8> = row.try_get("callback_locator").map_err(invalid)?;
        config.locator = Some(CallbackLocator::new(bytes.try_into().map_err(invalid)?));
        let number: i64 = row.try_get("secret_number").map_err(invalid)?;
        if number > 0 {
            config.secret_number = Some(Revision::new(number).map_err(invalid)?);
            config.replaced_at = Some(
                UtcTimestamp::from_offset_datetime(row.try_get("updated_at").map_err(invalid)?)
                    .map_err(invalid)?,
            );
        }
        config.last_authenticated_at = row
            .try_get::<Option<time::OffsetDateTime>, _>("last_authenticated_at")
            .map_err(invalid)?
            .map(UtcTimestamp::from_offset_datetime)
            .transpose()
            .map_err(invalid)?;
    }
    Ok(config)
}
impl PostgresPersistence {
    async fn project_webhook_read(
        &self,
        a: Access,
        project: ProjectId,
    ) -> Result<ProjectWebhookConfiguration, TenancyFailure> {
        let org = a.org().map_err(failure)?;
        let mut tx = begin(self, &a, Some(project), false)
            .await
            .map_err(failure)?;
        let row = load(&mut tx, org, project).await.map_err(failure)?;
        let value = metadata(
            &mut tx,
            org,
            project,
            summary(&row).map_err(failure)?.revision,
        )
        .await?;
        tx.commit().await.map_err(db)?;
        Ok(value)
    }
    async fn project_webhook_replace(
        &self,
        a: Access,
        project: ProjectId,
        c: ReplaceProjectWebhook,
    ) -> Result<ProjectWebhookConfiguration, TenancyFailure> {
        let org = a.org().map_err(failure)?;
        let mut tx = begin(self, &a, Some(project), false)
            .await
            .map_err(failure)?;
        let row = load(&mut tx, org, project).await.map_err(failure)?;
        let current = summary(&row).map_err(failure)?;
        if current.revision != c.expected {
            return Err(TenancyFailure::RevisionConflict);
        }
        // The API supplies an already encrypted, typed envelope. SQL constraints
        // retain the finite algorithm/key/nonce/size bounds independently.
        let inserted=sqlx::query("INSERT INTO linex.project_webhooks(organization_id,project_id,callback_locator,current_version_id,secret_number,updated_at) VALUES ($1,$2,$3,NULL,0,clock_timestamp()) ON CONFLICT(project_id) DO NOTHING")
            .bind(org.as_uuid()).bind(project.as_uuid()).bind(c.initial_locator.bytes().as_slice()).execute(&mut *tx).await.map_err(db)?.rows_affected();
        let head=sqlx::query("SELECT secret_number+1 AS number,callback_locator FROM linex.project_webhooks WHERE organization_id=$1 AND project_id=$2 FOR UPDATE")
            .bind(org.as_uuid()).bind(project.as_uuid()).fetch_one(&mut *tx).await.map_err(db)?;
        let number: i64 = head.try_get("number").map_err(invalid)?;
        let locator: Vec<u8> = head.try_get("callback_locator").map_err(invalid)?;
        let digest = Sha256::digest(&locator);
        if inserted == 1 {
            sqlx::query("INSERT INTO linex.project_webhook_routes(locator_hash,organization_id,project_id) VALUES ($3,$1,$2)")
            .bind(org.as_uuid()).bind(project.as_uuid()).bind(digest.as_slice()).execute(&mut *tx).await.map_err(db)?;
        }
        sqlx::query("INSERT INTO linex.credential_key_references(key_version) VALUES ($1) ON CONFLICT DO NOTHING")
            .bind(&c.envelope.key_version).execute(&mut *tx).await.map_err(db)?;
        sqlx::query("INSERT INTO linex.project_webhook_versions(id,organization_id,project_id,number,credential_type,algorithm,key_version,nonce,ciphertext,author_user_id,created_at) VALUES ($1,$2,$3,$4,'ticket_webhook_secret',$5,$6,$7,$8,$9,clock_timestamp())")
            .bind(c.version_id.as_uuid()).bind(org.as_uuid()).bind(project.as_uuid()).bind(number).bind(&c.envelope.algorithm).bind(&c.envelope.key_version).bind(&c.envelope.nonce).bind(&c.envelope.ciphertext).bind(a.actor().as_uuid()).execute(&mut *tx).await.map_err(db)?;
        sqlx::query("UPDATE linex.project_webhooks SET current_version_id=$3,secret_number=$4,updated_at=clock_timestamp() WHERE organization_id=$1 AND project_id=$2")
            .bind(org.as_uuid()).bind(project.as_uuid()).bind(c.version_id.as_uuid()).bind(number).execute(&mut *tx).await.map_err(db)?;
        super::operations::invalidate_configuration(&mut tx, &a, project).await?;
        let revision:i64=sqlx::query_scalar("UPDATE linex.projects SET revision=revision+1,updated_at=clock_timestamp() WHERE organization_id=$1 AND id=$2 RETURNING revision")
            .bind(org.as_uuid()).bind(project.as_uuid()).fetch_one(&mut *tx).await.map_err(db)?;
        audit(
            &mut tx,
            &a,
            project,
            "project.webhook.replace",
            None,
            Some(json!({"secret_number":number,"revision":revision})),
        )
        .await
        .map_err(failure)?;
        let value = metadata(
            &mut tx,
            org,
            project,
            Revision::new(revision).map_err(invalid)?,
        )
        .await?;
        tx.commit().await.map_err(db)?;
        Ok(value)
    }
}
impl ProjectWebhookRepository for PostgresPersistence {
    fn webhook(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
    ) -> BoxFuture<'_, Result<ProjectWebhookConfiguration, TenancyFailure>> {
        Box::pin(async move {
            let project = grant
                .scope()
                .project_id()
                .ok_or(TenancyFailure::Forbidden)?;
            self.project_webhook_read(Access::Configure(grant), project)
                .await
        })
    }
    fn replace_webhook(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        command: ReplaceProjectWebhook,
    ) -> BoxFuture<'_, Result<ProjectWebhookConfiguration, TenancyFailure>> {
        Box::pin(async move {
            let project = grant
                .scope()
                .project_id()
                .ok_or(TenancyFailure::Forbidden)?;
            self.project_webhook_replace(Access::Configure(grant), project, command)
                .await
        })
    }
}
impl PlatformProjectWebhookRepository for PostgresPersistence {
    fn webhook_as_admin(
        &self,
        context: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
    ) -> BoxFuture<'_, Result<ProjectWebhookConfiguration, TenancyFailure>> {
        Box::pin(self.project_webhook_read(Access::Admin(context, reason), project))
    }
    fn replace_webhook_as_admin(
        &self,
        context: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        command: ReplaceProjectWebhook,
    ) -> BoxFuture<'_, Result<ProjectWebhookConfiguration, TenancyFailure>> {
        Box::pin(self.project_webhook_replace(Access::Admin(context, reason), project, command))
    }
}
