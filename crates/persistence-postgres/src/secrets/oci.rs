use linex_application::{
    BoxFuture, TenancyFailure as Failure,
    connections::{ConnectionAuthority, CredentialEncryption, EncryptedCredential},
    secrets::{
        binding,
        oci::{
            AdmittedOciCheck, OciCheck, OciCheckFence, OciCheckObservation, OciCheckRepository,
            OciFailure, RegistryCredential,
        },
    },
};
use linex_domain::{DomainEventId, UtcTimestamp, secrets::SecretKind};
use serde_json::{Value, json};
use sqlx::Row;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Tx, audit, db, get, invalid};
use crate::{PostgresPersistence, connections::begin_authorized};

async fn validate(
    tx: &mut Tx<'_>,
    actor: &ConnectionAuthority,
    check: &OciCheck,
) -> Result<(), Failure> {
    let org = actor.organization_id()?;
    let head = get(tx, org, check.secret).await?;
    if head.removed_at.is_some() {
        return Err(Failure::NotFound);
    }
    if head.kind != SecretKind::OciRegistry {
        return Err(Failure::InvalidInput);
    }
    if head.revision != check.revision.get() || head.current_version_id != Some(check.version) {
        return Err(Failure::RevisionConflict);
    }
    let active = sqlx::query_scalar(
        "SELECT revoked_at IS NULL FROM linex.secret_value_versions
        WHERE organization_id=$1 AND secret_id=$2 AND id=$3",
    )
    .bind(org.as_uuid())
    .bind(check.secret.as_uuid())
    .bind(check.version.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    if active != Some(true) {
        return Err(Failure::RevisionConflict);
    }
    Ok(())
}

fn observation(check: &OciCheck, result: &str) -> Value {
    json!({
        "secret_id": check.secret,
        "version_id": check.version,
        "revision": check.revision.get(),
        "hostname": check.target.hostname(),
        "repository": check.target.repository(),
        "result": result,
    })
}

async fn target_generation(
    tx: &mut Tx<'_>,
    actor: &ConnectionAuthority,
    check: &OciCheck,
) -> Result<Option<DomainEventId>, Failure> {
    let generation = sqlx::query_scalar::<_, Uuid>(
        "SELECT generation FROM linex.secret_oci_check_targets
        WHERE organization_id=$1 AND secret_id=$2 AND version_id=$3 AND hostname=$4 AND repository=$5",
    )
    .bind(actor.organization_id()?.as_uuid())
    .bind(check.secret.as_uuid())
    .bind(check.version.as_uuid())
    .bind(check.target.hostname())
    .bind(check.target.repository())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    generation
        .map(DomainEventId::from_uuid)
        .transpose()
        .map_err(invalid)
}

async fn approve_target(
    tx: &mut Tx<'_>,
    actor: &ConnectionAuthority,
    check: &OciCheck,
) -> Result<DomainEventId, Failure> {
    if let Some(generation) = target_generation(tx, actor, check).await? {
        return Ok(generation);
    }
    if !matches!(actor, ConnectionAuthority::Owner(_)) {
        return Err(Failure::Forbidden);
    }
    let generation = DomainEventId::generate();
    sqlx::query(
        "INSERT INTO linex.secret_oci_check_targets
            (organization_id,secret_id,version_id,generation,hostname,repository)
        VALUES ($1,$2,$3,$4,$5,$6)
        ON CONFLICT (organization_id,secret_id,version_id) DO UPDATE
        SET generation=EXCLUDED.generation,hostname=EXCLUDED.hostname,repository=EXCLUDED.repository",
    )
    .bind(actor.organization_id()?.as_uuid())
    .bind(check.secret.as_uuid())
    .bind(check.version.as_uuid())
    .bind(generation.as_uuid())
    .bind(check.target.hostname())
    .bind(check.target.repository())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(generation)
}

async fn fence(
    tx: &mut Tx<'_>,
    actor: &ConnectionAuthority,
    target_generation: DomainEventId,
) -> Result<OciCheckFence, Failure> {
    let org = actor.organization_id()?;
    let organization_revision =
        sqlx::query_scalar("SELECT revision FROM linex.organizations WHERE id=$1")
            .bind(org.as_uuid())
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
    let owner_membership_revision = if let ConnectionAuthority::Owner(owner) = actor {
        Some(sqlx::query_scalar(
            "SELECT revision FROM linex.organization_memberships WHERE organization_id=$1 AND id=$2",
        )
        .bind(org.as_uuid())
        .bind(owner.membership_id().as_uuid())
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?)
    } else {
        None
    };
    Ok(OciCheckFence {
        target_generation,
        organization_revision,
        owner_membership_revision,
    })
}

impl OciCheckRepository for PostgresPersistence {
    fn admit_oci_check<'a>(
        &'a self,
        actor: &'a ConnectionAuthority,
        check: &'a OciCheck,
        encryption: &'a dyn CredentialEncryption,
    ) -> BoxFuture<'a, Result<AdmittedOciCheck, Failure>> {
        Box::pin(async move {
            let mut tx = begin_authorized(self, actor).await?;
            validate(&mut tx, actor, check).await?;
            let target_generation = approve_target(&mut tx, actor, check).await?;
            let fence = fence(&mut tx, actor, target_generation).await?;
            sqlx::query(
                "SELECT pg_catalog.set_config('linex.oci_check_secret',$1,true),
                        pg_catalog.set_config('linex.oci_check_version',$2,true),
                        pg_catalog.set_config('linex.oci_check_hostname',$3,true),
                        pg_catalog.set_config('linex.oci_check_repository',$4,true)",
            )
            .bind(check.secret.to_string())
            .bind(check.version.to_string())
            .bind(check.target.hostname())
            .bind(check.target.repository())
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            let org = actor.organization_id()?;
            let row = sqlx::query(
                "SELECT algorithm,key_version,nonce,ciphertext FROM linex.secret_value_envelopes
                WHERE organization_id=$1 AND secret_id=$2 AND version_id=$3",
            )
            .bind(org.as_uuid())
            .bind(check.secret.as_uuid())
            .bind(check.version.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?
            .ok_or(Failure::Unavailable)?;
            let material = encryption
                .decrypt(
                    binding(org, check.secret, check.version, SecretKind::OciRegistry)?,
                    &EncryptedCredential {
                        algorithm: row.try_get("algorithm").map_err(invalid)?,
                        key_version: row.try_get("key_version").map_err(invalid)?,
                        nonce: row.try_get("nonce").map_err(invalid)?,
                        ciphertext: row.try_get("ciphertext").map_err(invalid)?,
                    },
                )
                .map_err(|_| Failure::Unavailable)?;
            let credential =
                RegistryCredential::decode(material).map_err(|_| Failure::InvalidInput)?;
            audit(
                &mut tx,
                actor,
                "secret.oci_check_admitted",
                observation(check, "admitted"),
            )
            .await?;
            tx.commit().await.map_err(db)?;
            Ok(AdmittedOciCheck { fence, credential })
        })
    }

    fn finish_oci_check<'a>(
        &'a self,
        actor: &'a ConnectionAuthority,
        request: OciCheck,
        expected: OciCheckFence,
        result: Result<(), OciFailure>,
    ) -> BoxFuture<'a, Result<OciCheckObservation, Failure>> {
        Box::pin(async move {
            let mut tx = begin_authorized(self, actor).await?;
            validate(&mut tx, actor, &request).await?;
            let generation = target_generation(&mut tx, actor, &request)
                .await?
                .ok_or(Failure::RevisionConflict)?;
            if fence(&mut tx, actor, generation).await? != expected {
                return Err(Failure::RevisionConflict);
            }
            let checked_at = sqlx::query_scalar::<_, OffsetDateTime>("SELECT clock_timestamp()")
                .fetch_one(&mut *tx)
                .await
                .map_err(db)?;
            let checked_at = UtcTimestamp::from_offset_datetime(checked_at).map_err(invalid)?;
            audit(
                &mut tx,
                actor,
                "secret.oci_check_completed",
                observation(
                    &request,
                    result.map_or_else(OciFailure::as_str, |()| "healthy"),
                ),
            )
            .await?;
            tx.commit().await.map_err(db)?;
            Ok(OciCheckObservation {
                request,
                checked_at,
                result,
            })
        })
    }
}
