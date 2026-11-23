use crate::{
    PostgresPersistence,
    context::{
        PlaneSetupCallbackContext, PlaneSetupCallbackMode, begin_plane_setup_callback,
        begin_plane_setup_route,
    },
};
use linex_application::{
    BoxFuture, TenancyFailure,
    connections::EncryptedCredential,
    ports::providers::{ExternalId, TicketWebhookFormat},
    project_setup::webhook::{
        ProjectWebhookIngressRepository, VerifiedSetupDelivery, WebhookVerificationSnapshot,
    },
};
use linex_domain::{
    CorrelationId, CredentialVersionId, OrganizationId, ProjectId, ProviderConnectionId, Revision,
};
use sqlx::Row;
use std::fmt::Write as _;
fn db<T>(_: T) -> TenancyFailure {
    TenancyFailure::Unavailable
}
fn invalid<T>(_: T) -> TenancyFailure {
    TenancyFailure::Internal
}
pub(super) fn hash_hex(hash: [u8; 32]) -> String {
    let mut hex = String::with_capacity(64);
    for b in hash {
        write!(&mut hex, "{b:02x}").expect("writing a String is infallible");
    }
    hex
}
impl ProjectWebhookIngressRepository for PostgresPersistence {
    fn lookup(
        &self,
        locator_hash: [u8; 32],
    ) -> BoxFuture<'_, Result<Option<WebhookVerificationSnapshot>, TenancyFailure>> {
        Box::pin(async move {
            let hash = hash_hex(locator_hash);
            let correlation = CorrelationId::generate();
            let mut route = begin_plane_setup_route(&self.pool, &hash, correlation)
                .await
                .map_err(db)?;
            let row=sqlx::query("SELECT organization_id,project_id FROM linex.project_webhook_routes WHERE locator_hash=$1")
                .bind(locator_hash.as_slice()).fetch_optional(&mut *route).await.map_err(db)?;
            route.commit().await.map_err(db)?;
            let Some(row) = row else {
                return Ok(None);
            };
            let org = OrganizationId::from_uuid(row.try_get("organization_id").map_err(invalid)?)
                .map_err(invalid)?;
            let project = ProjectId::from_uuid(row.try_get("project_id").map_err(invalid)?)
                .map_err(invalid)?;
            let mut tx = begin_plane_setup_callback(
                &self.pool,
                PlaneSetupCallbackContext {
                    locator_hash: &hash,
                    organization: org,
                    project,
                    secret: None,
                    correlation,
                    mode: PlaneSetupCallbackMode::Read,
                },
            )
            .await
            .map_err(db)?;
            let active=sqlx::query_scalar::<_,bool>("SELECT true FROM linex.organizations WHERE id=$1 AND lifecycle_state='active' FOR UPDATE").bind(org.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?.unwrap_or(false);
            if !active {
                tx.commit().await.map_err(db)?;
                return Ok(None);
            }
            let revision=sqlx::query_scalar::<_,i64>("SELECT revision FROM linex.projects WHERE organization_id=$1 AND id=$2 AND ordinary_access FOR UPDATE")
                .bind(org.as_uuid()).bind(project.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?;
            let Some(revision) = revision else {
                tx.commit().await.map_err(db)?;
                return Ok(None);
            };
            let row=sqlx::query("SELECT v.id,v.algorithm,v.key_version,v.nonce,v.ciphertext,m.plane_connection_id,m.plane_project_id,c.revision AS plane_connection_revision FROM linex.project_webhooks h JOIN linex.project_webhook_versions v ON v.organization_id=h.organization_id AND v.project_id=h.project_id AND v.id=h.current_version_id JOIN linex.project_provider_mappings m ON m.organization_id=h.organization_id AND m.project_id=h.project_id JOIN linex.plane_connections c ON c.organization_id=m.organization_id AND c.id=m.plane_connection_id AND c.removed_at IS NULL WHERE h.organization_id=$1 AND h.project_id=$2")
                .bind(org.as_uuid()).bind(project.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?;
            let value = row
                .map(|row| {
                    Ok::<_, TenancyFailure>(WebhookVerificationSnapshot {
                        organization_id: org,
                        project_id: project,
                        project_revision: Revision::new(revision).map_err(invalid)?,
                        settings_id: None,
                        secret_version: CredentialVersionId::from_uuid(
                            row.try_get("id").map_err(invalid)?,
                        )
                        .map_err(invalid)?,
                        encrypted: EncryptedCredential {
                            algorithm: row.try_get("algorithm").map_err(invalid)?,
                            key_version: row.try_get("key_version").map_err(invalid)?,
                            nonce: row.try_get("nonce").map_err(invalid)?,
                            ciphertext: row.try_get("ciphertext").map_err(invalid)?,
                        },
                        plane_connection_id: ProviderConnectionId::from_uuid(
                            row.try_get("plane_connection_id").map_err(invalid)?,
                        )
                        .map_err(invalid)?,
                        plane_connection_revision: Revision::new(
                            row.try_get("plane_connection_revision").map_err(invalid)?,
                        )
                        .map_err(invalid)?,
                        plane_project_id: ExternalId::new(
                            row.try_get::<String, _>("plane_project_id")
                                .map_err(invalid)?,
                        )
                        .map_err(invalid)?,
                        locator_hash,
                    })
                })
                .transpose()?;
            tx.commit().await.map_err(db)?;
            Ok(value)
        })
    }
    fn record_authenticated(
        &self,
        delivery: VerifiedSetupDelivery,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let snapshot = delivery.snapshot();
            let observation = delivery.observation();
            let hash = hash_hex(snapshot.locator_hash);
            let mut tx = begin_plane_setup_callback(
                &self.pool,
                PlaneSetupCallbackContext {
                    locator_hash: &hash,
                    organization: snapshot.organization_id,
                    project: snapshot.project_id,
                    secret: Some(snapshot.secret_version),
                    correlation: CorrelationId::generate(),
                    mode: PlaneSetupCallbackMode::Verified,
                },
            )
            .await
            .map_err(db)?;
            let active=sqlx::query_scalar::<_,bool>("SELECT true FROM linex.organizations WHERE id=$1 AND lifecycle_state='active' FOR UPDATE").bind(snapshot.organization_id.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?.unwrap_or(false);
            if !active {
                return Err(TenancyFailure::Forbidden);
            }
            let revision=sqlx::query_scalar::<_,i64>("SELECT revision FROM linex.projects WHERE organization_id=$1 AND id=$2 AND ordinary_access FOR UPDATE")
                .bind(snapshot.organization_id.as_uuid()).bind(snapshot.project_id.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?;
            if revision != Some(snapshot.project_revision.get()) {
                return Err(TenancyFailure::Forbidden);
            }
            let matches=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM linex.project_webhooks h JOIN linex.project_provider_mappings m ON m.organization_id=h.organization_id AND m.project_id=h.project_id WHERE h.organization_id=$1 AND h.project_id=$2 AND h.current_version_id=$3 AND m.plane_connection_id=$4 AND m.plane_project_id=$5)")
                .bind(snapshot.organization_id.as_uuid()).bind(snapshot.project_id.as_uuid()).bind(snapshot.secret_version.as_uuid()).bind(snapshot.plane_connection_id.as_uuid()).bind(snapshot.plane_project_id.as_str()).fetch_one(&mut *tx).await.map_err(db)?;
            if !matches {
                return Err(TenancyFailure::Forbidden);
            }
            let inserted=sqlx::query("INSERT INTO linex.project_webhook_receipts(id,organization_id,project_id,project_revision,secret_version_id,plane_connection_id,plane_project_id,delivery_id,event_id,format,body_sha256,received_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,clock_timestamp()) ON CONFLICT(organization_id,plane_connection_id,delivery_id) DO NOTHING")
                .bind(linex_domain::DomainEventId::generate().as_uuid()).bind(snapshot.organization_id.as_uuid()).bind(snapshot.project_id.as_uuid()).bind(snapshot.project_revision.get()).bind(snapshot.secret_version.as_uuid()).bind(snapshot.plane_connection_id.as_uuid()).bind(snapshot.plane_project_id.as_str()).bind(observation.delivery_id.as_str()).bind(observation.event_id.as_ref().map(ExternalId::as_str)).bind(match observation.format {TicketWebhookFormat::Legacy=>"legacy",TicketWebhookFormat::V2=>"v2"}).bind(observation.body_sha256.as_slice()).execute(&mut *tx).await.map_err(db)?.rows_affected();
            if inserted == 0 {
                let same=sqlx::query_scalar::<_,bool>("SELECT body_sha256=$5 AND project_revision=$6 AND secret_version_id=$7 AND plane_project_id=$8 FROM linex.project_webhook_receipts WHERE organization_id=$1 AND project_id=$2 AND plane_connection_id=$3 AND delivery_id=$4")
                    .bind(snapshot.organization_id.as_uuid()).bind(snapshot.project_id.as_uuid()).bind(snapshot.plane_connection_id.as_uuid()).bind(observation.delivery_id.as_str()).bind(observation.body_sha256.as_slice()).bind(snapshot.project_revision.get()).bind(snapshot.secret_version.as_uuid()).bind(snapshot.plane_project_id.as_str()).fetch_optional(&mut *tx).await.map_err(db)?.unwrap_or(false);
                if !same {
                    return Err(TenancyFailure::Forbidden);
                }
            }
            tx.commit().await.map_err(db)
        })
    }
}
