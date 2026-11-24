//! Bounded dispatch and exact job transactions. Workflow writes are in transitions.

mod completion;
pub(super) use completion::{finish as finish_observed_job, finish_scoped_read};

use linex_application::{
    BoxFuture, TenancyFailure, TenantContext,
    workflow::{
        ExecutionSeed, WorkflowFailure,
        jobs::{
            ClaimedTaskJob, DISPATCH_LIMIT, DeliveryDecision, ExecutionJobInput, JobCompletion,
            JobFailure, JobLease, JobRoute, LEASE_SECONDS, PAYLOAD_VERSION, TaskJobKind,
            TaskJobRepository, can_claim, delivery_failure, renewed_deadline,
        },
        outbox::AdmissionMode,
        publication::PublicationRepository,
        transitions::{BoundExecution, CurrentTaskTicket, TaskRoute, VerifiedExecutionFact},
    },
};
use linex_domain::{DomainEventId, ExecutionId, OrganizationId, ProjectId, Revision, TaskId};
use sqlx::{Row, postgres::PgRow};
use time::OffsetDateTime;

use super::{PostgresPersistence, Tx, context_error, db, internal, now, timestamp};

pub(super) async fn enqueue(
    tx: &mut Tx<'_>,
    organization: OrganizationId,
    id: DomainEventId,
    kind: TaskJobKind,
) -> Result<(), WorkflowFailure> {
    sqlx::query("SELECT pg_catalog.set_config('linex.task_job_enqueue',$1,true)")
        .bind(id.to_string())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    let jobs = sqlx::query(
        "INSERT INTO linex.task_jobs
         (organization_id,id,project_id,task_id,task_revision,execution_id,kind,payload_version,priority,available_at)
         SELECT organization_id,id,project_id,task_id,task_revision,execution_id,kind,$4,$5,available_at
         FROM linex.task_transition_intents WHERE organization_id=$1 AND id=$2 AND kind=$3",
    )
    .bind(organization.as_uuid()).bind(id.as_uuid()).bind(kind.as_str())
    .bind(PAYLOAD_VERSION).bind(kind.priority()).execute(&mut **tx).await.map_err(db)?;
    let routes = sqlx::query(
        "INSERT INTO linex.task_job_dispatch (organization_id,job_id,kind,priority,due_at)
         SELECT organization_id,id,kind,priority,available_at FROM linex.task_jobs
         WHERE organization_id=$1 AND id=$2",
    )
    .bind(organization.as_uuid())
    .bind(id.as_uuid())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    if jobs.rows_affected() != 1 || routes.rows_affected() != 1 {
        return Err(WorkflowFailure::Conflict);
    }
    Ok(())
}

async fn scope_job(tx: &mut Tx<'_>, route: JobRoute) -> Result<(), WorkflowFailure> {
    sqlx::query("SELECT pg_catalog.set_config('linex.task_job_id',$1,true)")
        .bind(route.id.to_string())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(())
}

async fn begin_job(
    p: &PostgresPersistence,
    context: TenantContext,
    route: JobRoute,
) -> Result<Tx<'_>, WorkflowFailure> {
    let mut tx = crate::context::begin_task_job(&p.pool, context, route)
        .await
        .map_err(context_error)?;
    scope_job(&mut tx, route).await?;
    Ok(tx)
}

fn decode(lease: JobLease, row: &PgRow) -> Result<ClaimedTaskJob, WorkflowFailure> {
    Ok(ClaimedTaskJob {
        lease,
        kind: TaskJobKind::parse(row.try_get("kind").map_err(internal)?)
            .ok_or_else(|| internal(()))?,
        task: TaskRoute {
            organization: lease.route.organization,
            project: ProjectId::from_uuid(row.try_get("project_id").map_err(internal)?)
                .map_err(internal)?,
            task: TaskId::from_uuid(row.try_get("task_id").map_err(internal)?).map_err(internal)?,
        },
        issuing_revision: Revision::new(row.try_get("task_revision").map_err(internal)?)
            .map_err(internal)?,
        execution: row
            .try_get::<Option<uuid::Uuid>, _>("execution_id")
            .map_err(internal)?
            .map(ExecutionId::from_uuid)
            .transpose()
            .map_err(internal)?,
    })
}

async fn publish_due(
    tx: &mut Tx<'_>,
    route: JobRoute,
    due_at: Option<OffsetDateTime>,
) -> Result<(), WorkflowFailure> {
    let changed = sqlx::query(
        "UPDATE linex.task_job_dispatch SET due_at=$3 WHERE organization_id=$1 AND job_id=$2",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .bind(due_at)
    .execute(&mut **tx)
    .await
    .map_err(db)?
    .rows_affected();
    if changed == 1 {
        Ok(())
    } else {
        Err(internal(()))
    }
}

async fn claim(
    tx: &mut Tx<'_>,
    route: JobRoute,
    owner: DomainEventId,
) -> Result<Option<ClaimedTaskJob>, WorkflowFailure> {
    let Some(row) = sqlx::query(
        "SELECT project_id,task_id,task_revision,execution_id,kind,payload_version,attempts
         FROM linex.task_jobs WHERE organization_id=$1 AND id=$2 AND disposition IS NULL
           AND COALESCE(lease_until,available_at)<=clock_timestamp() FOR UPDATE SKIP LOCKED",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    else {
        return Ok(None);
    };
    let version: i32 = row.try_get("payload_version").map_err(internal)?;
    let kind: &str = row.try_get("kind").map_err(internal)?;
    let attempts = row.try_get("attempts").map_err(internal)?;
    let dead = if version != PAYLOAD_VERSION || TaskJobKind::parse(kind).is_none() {
        Some(JobFailure::UnsupportedPayload)
    } else if !can_claim(attempts) {
        Some(JobFailure::LeaseExpired)
    } else {
        None
    };
    if let Some(reason) = dead {
        sqlx::query(
            "UPDATE linex.task_jobs SET disposition='dead_letter',finished_at=clock_timestamp(),
               last_error=$3,lease_owner=NULL,lease_started_at=NULL,lease_until=NULL
             WHERE organization_id=$1 AND id=$2",
        )
        .bind(route.organization.as_uuid())
        .bind(route.id.as_uuid())
        .bind(reason.as_str())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        publish_due(tx, route, None).await?;
        return Ok(None);
    }
    let (fence, until) = sqlx::query_as::<_, (i64, OffsetDateTime)>(
        "WITH observed AS MATERIALIZED (SELECT clock_timestamp() AS at)
         UPDATE linex.task_jobs SET fence=fence+1,attempts=attempts+1,lease_owner=$3,
           lease_started_at=observed.at,lease_until=observed.at+make_interval(secs=>$4),
           last_error=CASE WHEN lease_owner IS NULL THEN last_error ELSE 'lease_expired' END
         FROM observed WHERE organization_id=$1 AND id=$2 RETURNING fence,lease_until",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .bind(owner.as_uuid())
    .bind(LEASE_SECONDS)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    publish_due(tx, route, Some(until)).await?;
    Ok(Some(decode(
        JobLease {
            route,
            owner,
            fence,
        },
        &row,
    )?))
}

/// Take the lock first. Each subsequent guarded write observes fresh database
/// time, including when this statement or a workflow aggregate lock had to wait.
async fn lock_lease(tx: &mut Tx<'_>, lease: JobLease) -> Result<Option<PgRow>, WorkflowFailure> {
    sqlx::query(
        "SELECT attempts,lease_started_at,lease_until,publication_send_fence
         FROM linex.task_jobs WHERE organization_id=$1 AND id=$2 AND lease_owner=$3
           AND fence=$4 AND disposition IS NULL FOR UPDATE",
    )
    .bind(lease.route.organization.as_uuid())
    .bind(lease.route.id.as_uuid())
    .bind(lease.owner.as_uuid())
    .bind(lease.fence)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)
}

impl PublicationRepository for PostgresPersistence {
    fn admit_publication(
        &self,
        lease: JobLease,
        lineage: DomainEventId,
    ) -> BoxFuture<'_, Result<Option<AdmissionMode>, WorkflowFailure>> {
        Box::pin(completion::admit_publication(self, lease, lineage))
    }

    fn reject_publication(&self, lease: JobLease) -> BoxFuture<'_, Result<(), WorkflowFailure>> {
        Box::pin(async move {
            let mut tx = begin_job(self, lease.route.manager_context(), lease.route).await?;
            sqlx::query(
                "UPDATE linex.task_jobs SET publication_send_fence=NULL
                 WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4
                   AND kind='verify_and_publish' AND disposition IS NULL AND lease_until>clock_timestamp()
                   AND publication_send_fence=fence",
            )
            .bind(lease.route.organization.as_uuid())
            .bind(lease.route.id.as_uuid())
            .bind(lease.owner.as_uuid())
            .bind(lease.fence)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            tx.commit().await.map_err(db)?;
            Ok(())
        })
    }
}

impl TaskJobRepository for PostgresPersistence {
    fn due_jobs(&self, kind: TaskJobKind) -> BoxFuture<'_, Result<Vec<JobRoute>, WorkflowFailure>> {
        Box::pin(async move {
            let mut tx = crate::context::begin_task_job_dispatch(&self.pool)
                .await
                .map_err(context_error)?;
            crate::compatibility::verify_history(&mut tx)
                .await
                .map_err(context_error)?;
            let rows = sqlx::query_as::<_, (uuid::Uuid, uuid::Uuid)>(
                "SELECT organization_id,job_id FROM linex.task_job_dispatch
                 WHERE kind=$1 AND due_at<=statement_timestamp()
                 ORDER BY due_at,priority DESC,job_id LIMIT $2",
            )
            .bind(kind.as_str())
            .bind(DISPATCH_LIMIT)
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?;
            tx.commit().await.map_err(db)?;
            rows.into_iter()
                .map(|(org, id)| {
                    Ok(JobRoute {
                        organization: OrganizationId::from_uuid(org).map_err(internal)?,
                        id: DomainEventId::from_uuid(id).map_err(internal)?,
                    })
                })
                .collect()
        })
    }

    fn claim_job(
        &self,
        context: TenantContext,
        route: JobRoute,
        owner: DomainEventId,
    ) -> BoxFuture<'_, Result<Option<ClaimedTaskJob>, WorkflowFailure>> {
        Box::pin(async move {
            let mut tx = begin_job(self, context, route).await?;
            let claimed = claim(&mut tx, route, owner).await?;
            tx.commit().await.map_err(db)?;
            Ok(claimed)
        })
    }

    fn renew_job(
        &self,
        context: TenantContext,
        lease: JobLease,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>> {
        Box::pin(async move {
            let mut tx = begin_job(self, context, lease.route).await?;
            let Some(row) = lock_lease(&mut tx, lease).await? else {
                return Ok(false);
            };
            let Some(deadline) = renewed_deadline(
                timestamp(&row, "lease_started_at")?,
                timestamp(&row, "lease_until")?,
                now(&mut tx).await?,
            ) else {
                return Ok(false);
            };
            let until = sqlx::query_scalar::<_, OffsetDateTime>(
                "UPDATE linex.task_jobs SET lease_until=$5
                 WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4
                   AND disposition IS NULL AND lease_until>clock_timestamp() AND $5>lease_until
                 RETURNING lease_until",
            )
            .bind(lease.route.organization.as_uuid())
            .bind(lease.route.id.as_uuid())
            .bind(lease.owner.as_uuid())
            .bind(lease.fence)
            .bind(deadline.as_offset_datetime())
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?;
            let Some(until) = until else {
                return Ok(false);
            };
            publish_due(&mut tx, lease.route, Some(until)).await?;
            tx.commit().await.map_err(db)?;
            Ok(true)
        })
    }

    fn fail_job(
        &self,
        context: TenantContext,
        lease: JobLease,
        reason: JobFailure,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>> {
        Box::pin(async move {
            let mut tx = begin_job(self, context, lease.route).await?;
            let Some(row) = lock_lease(&mut tx, lease).await? else {
                return Ok(false);
            };
            let attempts = row.try_get("attempts").map_err(internal)?;
            let (disposition, delay) = match delivery_failure(lease.route.id, attempts, reason) {
                DeliveryDecision::RetryAfter(delay) => (None, delay),
                DeliveryDecision::DeadLetter => (Some("dead_letter"), 0),
            };
            let changed =
                close_lease(&mut tx, lease, disposition, Some(reason), delay, None).await?;
            tx.commit().await.map_err(db)?;
            Ok(changed)
        })
    }

    fn execution_input(
        &self,
        context: TenantContext,
        lease: JobLease,
    ) -> BoxFuture<'_, Result<Option<ExecutionJobInput>, WorkflowFailure>> {
        Box::pin(completion::execution_input(self, context, lease))
    }

    fn complete_preparation<'a>(
        &'a self,
        context: TenantContext,
        lease: JobLease,
        seed: ExecutionSeed,
        ticket: CurrentTaskTicket<'a>,
    ) -> BoxFuture<'a, Result<JobCompletion, WorkflowFailure>> {
        Box::pin(completion::prepare(self, context, lease, seed, ticket))
    }

    fn complete_cleanup(
        &self,
        context: TenantContext,
        lease: JobLease,
    ) -> BoxFuture<'_, Result<JobCompletion, WorkflowFailure>> {
        Box::pin(completion::cleanup(self, context, lease))
    }

    fn cleanup_reservation(
        &self,
        context: TenantContext,
        lease: JobLease,
    ) -> BoxFuture<'_, Result<Option<DomainEventId>, WorkflowFailure>> {
        Box::pin(completion::cleanup_reservation(self, context, lease))
    }

    fn complete_execution(
        &self,
        context: TenantContext,
        lease: JobLease,
        binding: BoundExecution,
        fact: VerifiedExecutionFact,
    ) -> BoxFuture<'_, Result<JobCompletion, WorkflowFailure>> {
        Box::pin(completion::execution(
            self, context, lease, binding, fact, false,
        ))
    }

    fn complete_reserved_checkout(
        &self,
        context: TenantContext,
        lease: JobLease,
        binding: BoundExecution,
    ) -> BoxFuture<'_, Result<JobCompletion, WorkflowFailure>> {
        Box::pin(completion::execution(
            self,
            context,
            lease,
            binding,
            VerifiedExecutionFact::WorkerSelfCheckAndCheckout,
            true,
        ))
    }
}

pub(super) async fn read_current(
    p: &PostgresPersistence,
    context: TenantContext,
    lease: JobLease,
    expected_kind: Option<TaskJobKind>,
) -> Result<Option<ClaimedTaskJob>, WorkflowFailure> {
    let mut tx = begin_job(p, context, lease.route).await?;
    let row = sqlx::query(
        "SELECT project_id,task_id,task_revision,execution_id,kind,payload_version
         FROM linex.task_jobs WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4
           AND disposition IS NULL AND lease_until>clock_timestamp()",
    )
    .bind(lease.route.organization.as_uuid())
    .bind(lease.route.id.as_uuid())
    .bind(lease.owner.as_uuid())
    .bind(lease.fence)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let kind: &str = row.try_get("kind").map_err(internal)?;
    if row.try_get::<i32, _>("payload_version").map_err(internal)? != PAYLOAD_VERSION
        || expected_kind.is_some_and(|expected| kind != expected.as_str())
    {
        return Err(TenancyFailure::Forbidden.into());
    }
    Ok(Some(decode(lease, &row)?))
}

/// The caller holds the job row lock. Recheck the strict expiry predicate in
/// the write itself, even after staging workflow writes or waiting on a lock.
async fn close_lease(
    tx: &mut Tx<'_>,
    lease: JobLease,
    disposition: Option<&str>,
    error: Option<JobFailure>,
    delay: i64,
    result: Option<Revision>,
) -> Result<bool, WorkflowFailure> {
    let due = sqlx::query_scalar::<_, Option<OffsetDateTime>>(
        "WITH observed AS MATERIALIZED (SELECT clock_timestamp() AS at)
         UPDATE linex.task_jobs SET disposition=$5,last_error=$6,
           available_at=CASE WHEN $5::text IS NULL THEN observed.at+make_interval(secs=>$7) ELSE available_at END,
           finished_at=CASE WHEN $5::text IS NOT NULL THEN observed.at END,
           lease_owner=NULL,lease_started_at=NULL,lease_until=NULL,result_revision=$8
         FROM observed WHERE organization_id=$1 AND id=$2 AND lease_owner=$3 AND fence=$4
           AND disposition IS NULL AND lease_until>observed.at
         RETURNING CASE WHEN disposition IS NULL THEN available_at END",
    )
    .bind(lease.route.organization.as_uuid()).bind(lease.route.id.as_uuid())
    .bind(lease.owner.as_uuid()).bind(lease.fence).bind(disposition).bind(error.map(JobFailure::as_str))
    .bind(delay).bind(result.map(Revision::get)).fetch_optional(&mut **tx).await.map_err(db)?;
    let Some(due) = due else {
        return Ok(false);
    };
    publish_due(tx, lease.route, due).await?;
    Ok(true)
}
