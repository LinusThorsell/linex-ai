//! Fenced, tenant-scoped consumption of Plane ingress work.
mod eligibility;
use crate::{
    PostgresPersistence,
    context::{begin_plane_dispatch, begin_plane_work},
};
use linex_application::{
    BoxFuture, TenancyFailure, TenantContext,
    plane_ingestion::{
        ExpiredPlaneObject, PlaneRetry, PlaneWorkKind, PlaneWorkLease, PlaneWorkRepository,
        PlaneWorkRoute,
    },
    ports::providers::{ExternalId, ObjectKey, ResourceScope},
};
use linex_domain::{DomainEventId, OrganizationId, ProjectId, ProviderConnectionId};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};

type Tx<'a> = Transaction<'a, Postgres>;

fn unavailable<T>(_: T) -> TenancyFailure {
    TenancyFailure::Unavailable
}

fn invalid<T>(_: T) -> TenancyFailure {
    TenancyFailure::Internal
}

fn route(row: &PgRow) -> Result<PlaneWorkRoute, TenancyFailure> {
    Ok(PlaneWorkRoute {
        organization: OrganizationId::from_uuid(row.try_get("organization_id").map_err(invalid)?)
            .map_err(invalid)?,
        project: ProjectId::from_uuid(row.try_get("project_id").map_err(invalid)?)
            .map_err(invalid)?,
        delivery: DomainEventId::from_uuid(row.try_get("delivery_id").map_err(invalid)?)
            .map_err(invalid)?,
        kind: match row.try_get::<&str, _>("kind").map_err(invalid)? {
            "eligibility" => PlaneWorkKind::Eligibility,
            "raw_expiry" => PlaneWorkKind::RawExpiry,
            _ => return Err(TenancyFailure::Internal),
        },
    })
}

async fn require_lease(tx: &mut Tx<'_>, lease: PlaneWorkLease) -> Result<(), TenancyFailure> {
    let route = lease.route;
    let found = sqlx::query_scalar::<_, bool>(
        "SELECT true FROM linex.plane_ingestion_queue
         WHERE organization_id=$1 AND project_id=$2 AND delivery_id=$3 AND kind=$4
           AND fence=$5 AND finished_at IS NULL AND lease_until>clock_timestamp() FOR UPDATE",
    )
    .bind(route.organization.as_uuid())
    .bind(route.project.as_uuid())
    .bind(route.delivery.as_uuid())
    .bind(route.kind.as_str())
    .bind(lease.fence)
    .fetch_optional(&mut **tx)
    .await
    .map_err(unavailable)?;
    if found != Some(true) {
        return Err(TenancyFailure::Forbidden);
    }
    sqlx::query("SELECT pg_catalog.set_config('linex.plane_job_fence',$1,true)")
        .bind(lease.fence.to_string())
        .execute(&mut **tx)
        .await
        .map_err(unavailable)?;
    Ok(())
}

async fn finish_work(
    tx: &mut Tx<'_>,
    lease: PlaneWorkLease,
    retry: Option<PlaneRetry>,
) -> Result<(), TenancyFailure> {
    let route = lease.route;
    let (reset, seconds) = match retry {
        Some(PlaneRetry::AfterSeconds(seconds)) => (None, Some(seconds)),
        Some(PlaneRetry::AfterProviderReset { reset, seconds }) => (reset, Some(seconds)),
        None => (None, None),
    };
    let jitter = u32::from(route.delivery.as_uuid().as_bytes()[15]) % 5;
    let at = reset.map(linex_domain::UtcTimestamp::as_offset_datetime);
    let changed = sqlx::query(
        "WITH observed AS (SELECT clock_timestamp() AS ts)
         UPDATE linex.plane_ingestion_queue
         SET lease_until=NULL, finished_at=CASE WHEN $6::bigint IS NULL THEN observed.ts ELSE NULL END,
             available_at=CASE WHEN $6::bigint IS NULL THEN available_at
               ELSE GREATEST(observed.ts+($6*INTERVAL '1 second'),$7::timestamptz)+($8*INTERVAL '1 second') END
         FROM observed
         WHERE organization_id=$1 AND project_id=$2 AND delivery_id=$3 AND kind=$4
           AND fence=$5 AND finished_at IS NULL AND lease_until>observed.ts",
    )
    .bind(route.organization.as_uuid()).bind(route.project.as_uuid())
    .bind(route.delivery.as_uuid()).bind(route.kind.as_str()).bind(lease.fence)
    .bind(seconds.map(i64::from)).bind(at).bind(i64::from(jitter))
    .execute(&mut **tx).await.map_err(unavailable)?.rows_affected();
    if changed != 1 {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(())
}

impl PlaneWorkRepository for PostgresPersistence {
    fn due_work(&self) -> BoxFuture<'_, Result<Vec<PlaneWorkRoute>, TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin_plane_dispatch(&self.pool)
                .await
                .map_err(unavailable)?;
            let rows = sqlx::query(
                "SELECT organization_id,project_id,delivery_id,kind FROM linex.plane_ingestion_queue
                 WHERE finished_at IS NULL AND available_at<=statement_timestamp()
                 ORDER BY available_at,delivery_id,kind LIMIT 16",
            ).fetch_all(&mut *tx).await.map_err(unavailable)?;
            let routes = rows.iter().map(route).collect::<Result<_, _>>()?;
            tx.commit().await.map_err(unavailable)?;
            Ok(routes)
        })
    }

    fn claim_work(
        &self,
        context: TenantContext,
        route: PlaneWorkRoute,
    ) -> BoxFuture<'_, Result<Option<PlaneWorkLease>, TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin_plane_work(&self.pool, context, route)
                .await
                .map_err(unavailable)?;
            if route.kind == PlaneWorkKind::Eligibility
                && competing_eligibility(&mut tx, route).await?
            {
                tx.commit().await.map_err(unavailable)?;
                return Ok(None);
            }
            let fence = sqlx::query_scalar(
                "WITH deadline AS (SELECT clock_timestamp()+INTERVAL '45 seconds' AS ts)
                 UPDATE linex.plane_ingestion_queue
                 SET fence=fence+1,available_at=deadline.ts,lease_until=deadline.ts FROM deadline
                 WHERE organization_id=$1 AND project_id=$2 AND delivery_id=$3 AND kind=$4
                   AND finished_at IS NULL AND available_at<=clock_timestamp()
                 RETURNING fence",
            )
            .bind(route.organization.as_uuid())
            .bind(route.project.as_uuid())
            .bind(route.delivery.as_uuid())
            .bind(route.kind.as_str())
            .fetch_optional(&mut *tx)
            .await
            .map_err(unavailable)?;
            tx.commit().await.map_err(unavailable)?;
            Ok(fence.map(|fence| PlaneWorkLease { route, fence }))
        })
    }

    fn expired_object(
        &self,
        context: TenantContext,
        lease: PlaneWorkLease,
    ) -> BoxFuture<'_, Result<ExpiredPlaneObject, TenancyFailure>> {
        Box::pin(async move {
            let route = lease.route;
            if route.kind != PlaneWorkKind::RawExpiry {
                return Err(TenancyFailure::Forbidden);
            }
            let mut tx = begin_plane_work(&self.pool, context, route)
                .await
                .map_err(unavailable)?;
            require_lease(&mut tx, lease).await?;
            let row = sqlx::query(
                "SELECT raw_key,connection_id,plane_project_id FROM linex.plane_ingested_deliveries
                 WHERE organization_id=$1 AND project_id=$2 AND delivery_id=$3 AND raw_expires_at<=clock_timestamp()",
            )
            .bind(route.organization.as_uuid()).bind(route.project.as_uuid()).bind(route.delivery.as_uuid())
            .fetch_optional(&mut *tx).await.map_err(unavailable)?.ok_or(TenancyFailure::Forbidden)?;
            let key: Vec<u8> = row.try_get("raw_key").map_err(invalid)?;
            let object = ExpiredPlaneObject {
                key: ObjectKey(key.try_into().map_err(invalid)?),
                scope: ResourceScope {
                    organization_id: route.organization,
                    connection_id: ProviderConnectionId::from_uuid(
                        row.try_get("connection_id").map_err(invalid)?,
                    )
                    .map_err(invalid)?,
                    namespace: ExternalId::new(
                        row.try_get::<String, _>("plane_project_id")
                            .map_err(invalid)?,
                    )
                    .map_err(invalid)?,
                },
            };
            tx.commit().await.map_err(unavailable)?;
            Ok(object)
        })
    }

    fn finish_expiry(
        &self,
        context: TenantContext,
        lease: PlaneWorkLease,
        retry: Option<PlaneRetry>,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            if lease.route.kind != PlaneWorkKind::RawExpiry {
                return Err(TenancyFailure::Forbidden);
            }
            let mut tx = begin_plane_work(&self.pool, context, lease.route)
                .await
                .map_err(unavailable)?;
            finish_work(&mut tx, lease, retry).await?;
            tx.commit().await.map_err(unavailable)
        })
    }
}

async fn competing_eligibility(
    tx: &mut Tx<'_>,
    route: PlaneWorkRoute,
) -> Result<bool, TenancyFailure> {
    // Serialize provider reads within the selected project, including across
    // replicas. A later read cannot commit ahead of an older in-flight read.
    sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended($1,0))")
        .bind(format!("plane-eligibility:{}", route.project))
        .execute(&mut **tx)
        .await
        .map_err(unavailable)?;
    sqlx::query("SELECT pg_catalog.set_config('linex.plane_job_claim','eligibility',true)")
        .execute(&mut **tx)
        .await
        .map_err(unavailable)?;
    let deadline: Option<time::OffsetDateTime> = sqlx::query_scalar(
        "SELECT lease_until FROM linex.plane_ingestion_queue
         WHERE organization_id=$1 AND project_id=$2 AND delivery_id<>$3
           AND kind='eligibility' AND finished_at IS NULL AND lease_until>clock_timestamp()
         ORDER BY lease_until LIMIT 1",
    )
    .bind(route.organization.as_uuid())
    .bind(route.project.as_uuid())
    .bind(route.delivery.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(unavailable)?;
    if let Some(deadline) = deadline {
        sqlx::query(
            "UPDATE linex.plane_ingestion_queue SET available_at=LEAST($4,clock_timestamp()+INTERVAL '2 seconds'),
                 lease_until=NULL
             WHERE organization_id=$1 AND project_id=$2 AND delivery_id=$3 AND kind='eligibility'
               AND finished_at IS NULL AND available_at<=clock_timestamp()",
        )
        .bind(route.organization.as_uuid()).bind(route.project.as_uuid()).bind(route.delivery.as_uuid()).bind(deadline)
        .execute(&mut **tx).await.map_err(unavailable)?;
        return Ok(true);
    }
    Ok(false)
}
