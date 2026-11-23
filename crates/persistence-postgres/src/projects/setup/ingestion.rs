use super::ingress::hash_hex;
use crate::{
    PostgresPersistence,
    context::{PlaneSetupCallbackContext, PlaneSetupCallbackMode, begin_plane_setup_callback},
    workflow::append_delivery_reference,
};
use linex_application::{
    BoxFuture, TenancyFailure,
    plane_ingestion::{DeliveryReservation, PlaneDeliveryRepository, VerifiedPlaneDelivery},
    ports::providers::{ExternalId, ObjectKey, TicketWebhookFormat, UntrustedText},
    workflow::{DeliveryProvider, DeliveryRecord, WorkflowFailure},
};
use linex_domain::DomainEventId;
use sqlx::{Postgres, Row, Transaction};

type Tx<'a> = Transaction<'a, Postgres>;

fn unavailable<T>(_: T) -> TenancyFailure {
    TenancyFailure::Unavailable
}

fn invalid<T>(_: T) -> TenancyFailure {
    TenancyFailure::Internal
}

async fn begin<'a>(
    repository: &'a PostgresPersistence,
    proof: &VerifiedPlaneDelivery,
) -> Result<Tx<'a>, TenancyFailure> {
    let snapshot = proof.snapshot();
    let org = snapshot.organization_id.as_uuid();
    let project = snapshot.project_id.as_uuid();
    let hash = hash_hex(snapshot.locator_hash);
    let mut tx = begin_plane_setup_callback(
        &repository.pool,
        PlaneSetupCallbackContext {
            locator_hash: &hash,
            organization: snapshot.organization_id,
            project: snapshot.project_id,
            secret: Some(snapshot.secret_version),
            correlation: proof.correlation(),
            mode: PlaneSetupCallbackMode::Verified,
        },
    )
    .await
    .map_err(unavailable)?;
    // Match the organization -> project -> connection order used by configuration.
    let active = sqlx::query_scalar::<_, bool>(
        "SELECT true FROM linex.organizations WHERE id=$1 AND lifecycle_state='active' FOR UPDATE",
    )
    .bind(org)
    .fetch_optional(&mut *tx)
    .await
    .map_err(unavailable)?;
    if active != Some(true) {
        return Err(TenancyFailure::Forbidden);
    }
    let revision = sqlx::query_scalar::<_, i64>(
        "SELECT revision FROM linex.projects WHERE organization_id=$1 AND id=$2 AND ordinary_access FOR UPDATE",
    )
    .bind(org)
    .bind(project)
    .fetch_optional(&mut *tx)
    .await
    .map_err(unavailable)?;
    if revision != Some(snapshot.project_revision.get()) {
        return Err(TenancyFailure::Forbidden);
    }
    let connection_revision = sqlx::query_scalar::<_, i64>(
        "SELECT c.revision FROM linex.plane_connections c
         JOIN linex.project_provider_mappings m ON m.organization_id=c.organization_id AND m.plane_connection_id=c.id
         JOIN linex.project_webhooks h ON h.organization_id=m.organization_id AND h.project_id=m.project_id
         WHERE c.organization_id=$1 AND m.project_id=$2 AND h.current_version_id=$3
           AND c.id=$4 AND m.plane_project_id=$5 AND c.removed_at IS NULL
         FOR SHARE OF c",
    )
    .bind(org)
    .bind(project)
    .bind(snapshot.secret_version.as_uuid())
    .bind(snapshot.plane_connection_id.as_uuid())
    .bind(snapshot.plane_project_id.as_str())
    .fetch_optional(&mut *tx)
    .await
    .map_err(unavailable)?;
    if connection_revision != Some(snapshot.plane_connection_revision.get()) {
        return Err(TenancyFailure::Forbidden);
    }
    sqlx::query("SELECT pg_catalog.set_config('linex.plane_admitted_connection',$1,true)")
        .bind(snapshot.plane_connection_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(unavailable)?;
    Ok(tx)
}

fn version(proof: &VerifiedPlaneDelivery) -> &'static str {
    match proof.event().format {
        TicketWebhookFormat::Legacy => "legacy",
        TicketWebhookFormat::V2 => "v2",
    }
}

impl PlaneDeliveryRepository for PostgresPersistence {
    fn reserve_delivery<'a>(
        &'a self,
        proof: &'a VerifiedPlaneDelivery,
        key: ObjectKey,
    ) -> BoxFuture<'a, Result<DeliveryReservation, TenancyFailure>> {
        Box::pin(async move {
            let snapshot = proof.snapshot();
            let event = proof.event();
            let mut tx = begin(self, proof).await?;
            let delivery = append_delivery_reference(
                &mut tx,
                snapshot.organization_id,
                snapshot.project_id,
                &DeliveryRecord {
                    id: DomainEventId::generate(),
                    provider: DeliveryProvider::Plane,
                    connection_id: snapshot.plane_connection_id,
                    external_id: event.delivery_id.as_str().into(),
                    event_kind: event.kind.as_str().into(),
                    api_version: Some(version(proof).into()),
                    source_version: None,
                    body_sha256: event.body_sha256,
                },
            )
            .await
            .map_err(|error| match error {
                WorkflowFailure::Conflict => TenancyFailure::Forbidden,
                WorkflowFailure::Access(error) => error,
                _ => TenancyFailure::Internal,
            })?;
            let org = snapshot.organization_id.as_uuid();
            let project = snapshot.project_id.as_uuid();
            let comment = event.comment.as_ref();
            sqlx::query(
                "WITH observed AS (SELECT clock_timestamp() AS ts)
                 INSERT INTO linex.plane_ingested_deliveries
                   (organization_id,project_id,delivery_id,connection_id,plane_project_id,project_revision,
                    connection_revision,secret_version_id,correlation_id,event_id,event_kind,project_confirmed,
                    work_item_id,comment_id,comment_actor_id,comment_body,raw_key,reserved_at,raw_expires_at)
                 SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,ts,ts+INTERVAL '168 hours' FROM observed
                 ON CONFLICT (organization_id,project_id,delivery_id) DO NOTHING",
            )
            .bind(org)
            .bind(project)
            .bind(delivery.as_uuid())
            .bind(snapshot.plane_connection_id.as_uuid())
            .bind(snapshot.plane_project_id.as_str())
            .bind(snapshot.project_revision.get())
            .bind(snapshot.plane_connection_revision.get())
            .bind(snapshot.secret_version.as_uuid())
            .bind(proof.correlation().as_uuid())
            .bind(event.event_id.as_ref().map(ExternalId::as_str))
            .bind(event.kind.as_str())
            .bind(event.project_id.is_some())
            .bind(event.work_item_id.as_ref().map(ExternalId::as_str))
            .bind(comment.map(|value| value.id.as_str()))
            .bind(comment.and_then(|value| value.actor_id.as_ref()).map(ExternalId::as_str))
            .bind(comment.and_then(|value| value.body.as_ref()).map(UntrustedText::as_str))
            .bind(key.0.as_slice())
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
            sqlx::query(
                "INSERT INTO linex.plane_ingestion_queue (organization_id,project_id,delivery_id,kind,available_at)
                 SELECT organization_id,project_id,delivery_id,'raw_expiry',raw_expires_at
                 FROM linex.plane_ingested_deliveries WHERE organization_id=$1 AND project_id=$2 AND delivery_id=$3
                 ON CONFLICT DO NOTHING",
            )
            .bind(org)
            .bind(project)
            .bind(delivery.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
            let row = sqlx::query(
                "SELECT accepted_at IS NOT NULL AS accepted, raw_key,
                   raw_expires_at>clock_timestamp()+INTERVAL '60 seconds' AND project_revision=$4 AND connection_revision=$5
                   AND secret_version_id=$6 AND plane_project_id=$7 AS upload_allowed
                 FROM linex.plane_ingested_deliveries
                 WHERE organization_id=$1 AND project_id=$2 AND delivery_id=$3",
            )
            .bind(org)
            .bind(project)
            .bind(delivery.as_uuid())
            .bind(snapshot.project_revision.get())
            .bind(snapshot.plane_connection_revision.get())
            .bind(snapshot.secret_version.as_uuid())
            .bind(snapshot.plane_project_id.as_str())
            .fetch_one(&mut *tx)
            .await
            .map_err(unavailable)?;
            let reservation = if row.try_get::<bool, _>("accepted").map_err(invalid)? {
                DeliveryReservation::Accepted
            } else if row.try_get::<bool, _>("upload_allowed").map_err(invalid)? {
                let stored_key: Vec<u8> = row.try_get("raw_key").map_err(invalid)?;
                DeliveryReservation::StoreRaw {
                    delivery,
                    key: ObjectKey(stored_key.try_into().map_err(invalid)?),
                }
            } else {
                return Err(TenancyFailure::Forbidden);
            };
            tx.commit().await.map_err(unavailable)?;
            Ok(reservation)
        })
    }

    fn accept_delivery<'a>(
        &'a self,
        proof: &'a VerifiedPlaneDelivery,
        delivery: DomainEventId,
        key: ObjectKey,
    ) -> BoxFuture<'a, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let snapshot = proof.snapshot();
            let event = proof.event();
            let org = snapshot.organization_id.as_uuid();
            let project = snapshot.project_id.as_uuid();
            let mut tx = begin(self, proof).await?;
            let changed = sqlx::query(
                "WITH observed AS (SELECT clock_timestamp() AS ts)
                 UPDATE linex.plane_ingested_deliveries
                 SET accepted_at=observed.ts, processing_status=$9 FROM observed
                 WHERE organization_id=$1 AND project_id=$2 AND delivery_id=$3 AND raw_key=$4
                   AND project_revision=$5 AND connection_revision=$6 AND secret_version_id=$7
                   AND plane_project_id=$8 AND accepted_at IS NULL AND raw_expires_at>observed.ts",
            )
            .bind(org)
            .bind(project)
            .bind(delivery.as_uuid())
            .bind(key.0.as_slice())
            .bind(snapshot.project_revision.get())
            .bind(snapshot.plane_connection_revision.get())
            .bind(snapshot.secret_version.as_uuid())
            .bind(snapshot.plane_project_id.as_str())
            .bind(if event.kind.checks_eligibility() {
                "pending"
            } else {
                "deferred"
            })
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?
            .rows_affected();
            if changed == 1 && event.kind.checks_eligibility() {
                sqlx::query(
                    "INSERT INTO linex.plane_ingestion_queue (organization_id,project_id,delivery_id,kind,available_at)
                     SELECT organization_id,project_id,delivery_id,'eligibility',accepted_at
                     FROM linex.plane_ingested_deliveries WHERE organization_id=$1 AND project_id=$2 AND delivery_id=$3",
                )
                .bind(org)
                .bind(project)
                .bind(delivery.as_uuid())
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
            }
            if changed == 0 {
                let accepted = sqlx::query_scalar::<_, bool>(
                    "SELECT accepted_at IS NOT NULL FROM linex.plane_ingested_deliveries
                     WHERE organization_id=$1 AND project_id=$2 AND delivery_id=$3 AND raw_key=$4",
                )
                .bind(org)
                .bind(project)
                .bind(delivery.as_uuid())
                .bind(key.0.as_slice())
                .fetch_optional(&mut *tx)
                .await
                .map_err(unavailable)?;
                if accepted != Some(true) {
                    return Err(TenancyFailure::Forbidden);
                }
            } else if event.project_id.is_some() {
                // Minimal deletes and comments with no matching project identity
                // are retained, but cannot satisfy the M3.6 verification gate.
                sqlx::query(
                    "INSERT INTO linex.project_webhook_receipts
                       (id,organization_id,project_id,project_revision,secret_version_id,plane_connection_id,
                        plane_project_id,delivery_id,event_id,format,body_sha256,received_at)
                     VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,clock_timestamp())
                     ON CONFLICT(organization_id,plane_connection_id,delivery_id) DO NOTHING",
                )
                .bind(DomainEventId::generate().as_uuid())
                .bind(org)
                .bind(project)
                .bind(snapshot.project_revision.get())
                .bind(snapshot.secret_version.as_uuid())
                .bind(snapshot.plane_connection_id.as_uuid())
                .bind(snapshot.plane_project_id.as_str())
                .bind(event.delivery_id.as_str())
                .bind(event.event_id.as_ref().map(ExternalId::as_str))
                .bind(version(proof))
                .bind(event.body_sha256.as_slice())
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
            }
            tx.commit().await.map_err(unavailable)
        })
    }
}
