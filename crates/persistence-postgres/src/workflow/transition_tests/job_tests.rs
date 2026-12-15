//! M4.4 qualification through real commands, scoped jobs and verified results.

use super::*;
use linex_application::workflow::{
    jobs::{
        ClaimedTaskJob, JobCompletion, JobFailure, JobLease, JobRoute, TaskJobKind,
        TaskJobRepository,
    },
    transitions::BoundExecution,
};
type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;
use std::{
    fmt::Debug,
    future::Future,
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    time::Duration,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn postgres_m4_4_contract() {
    let f = fixture_through(Some(18)).await;
    eprintln!("M4.4 populated upgrade and plans");
    backfill_and_unforced_plans(&f).await;
    set_test_project_lifecycle(&f, f.config.scope().project_id().unwrap(), "enabled").await;
    eprintln!("M4.4 process takeover and atomic commit");
    process_takeover_and_atomic_result(&f).await;
    eprintln!("M4.4 renewal, retry and isolation");
    renewal_and_retry(&f).await;
    invalid_versions_and_isolation(&f).await;
    eprintln!("M4.4 execution fencing and replacement");
    execution_fencing_and_cleanup(&f).await;
    automatic_task_retry(&f).await;
    eprintln!("M4.4 authorization and lifecycle barriers");
    organization_barrier(&f).await;
    actor_and_lifecycle_barriers(&f).await;
    assert_context_cleared(f.first.as_ref()).await;
    assert_context_cleared(f.second.as_ref()).await;
    f.first.close().await;
    f.second.close().await;
}

struct Prepared {
    current: TaskStatus,
    route: JobRoute,
    item: WorkItem,
    trigger: ExternalId,
    project_revision: Revision,
}

impl Prepared {
    fn ticket(&self) -> CurrentTaskTicket<'_> {
        CurrentTaskTicket {
            item: &self.item,
            trigger_label: &self.trigger,
            automation_identity: None,
            project_revision: self.project_revision,
            task_revision: self.current.revision,
        }
    }

    async fn finish(&self, f: &Fixture, lease: JobLease) -> Result<JobCompletion, WorkflowFailure> {
        f.second
            .complete_preparation(
                self.route.manager_context(),
                lease,
                f.execution(self.current.id, self.current.revision),
                self.ticket(),
            )
            .await
    }
}

async fn prepare_task(f: &Fixture, key: &str, grant: WorkGrant) -> Prepared {
    let current = new_task(f, key).await;
    let trigger = ExternalId::new("job-verified-trigger").unwrap();
    let item = work_item(f, key, &trigger);
    let project_revision = project_revision(f, current.project_id).await;
    let issued = command(current, TaskCommandKind::Continue, key);
    let facts = || CommandFacts {
        ticket: Some(CurrentTaskTicket {
            item: &item,
            trigger_label: &trigger,
            automation_identity: None,
            project_revision,
            task_revision: current.revision,
        }),
        branch: BranchRecovery::NoRetainedBranch,
    };
    let accepted = execute_command(f.first.as_ref(), grant, issued.clone(), facts())
        .await
        .unwrap();
    assert!(!accepted.replayed);
    assert!(
        execute_command(f.second.as_ref(), grant, issued.clone(), facts())
            .await
            .unwrap()
            .replayed
    );
    assert_eq!(
        execute_command(
            f.second.as_ref(),
            grant,
            CommandRecord {
                fingerprint: [1; 32],
                ..issued
            },
            facts(),
        )
        .await,
        Err(WorkflowFailure::Conflict)
    );
    assert_eq!(intent_count(f, current.id, "prepare_attempt").await, 1);
    Prepared {
        current: status(f, current.id).await,
        route: intent(f, current.id, TaskJobKind::PrepareAttempt).await,
        item,
        trigger,
        project_revision,
    }
}

async fn intent(f: &Fixture, task: TaskId, kind: TaskJobKind) -> JobRoute {
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let id = sqlx::query_scalar("SELECT id FROM linex.task_transition_intents WHERE task_id=$1 AND kind=$2 ORDER BY task_revision DESC LIMIT 1")
        .bind(task.as_uuid()).bind(kind.as_str()).fetch_one(&mut *tx).await.unwrap();
    JobRoute {
        organization: f.owner.organization_id(),
        id: DomainEventId::from_uuid(id).unwrap(),
    }
}

async fn take(p: &PostgresPersistence, route: JobRoute) -> ClaimedTaskJob {
    p.claim_job(route.manager_context(), route, DomainEventId::generate())
        .await
        .unwrap()
        .expect("job should be claimable")
}

pub(super) async fn settle_browser_operations(
    f: &Fixture,
    task: TaskStatus,
    work_item_key: &str,
    jobs: [uuid::Uuid; 3],
) -> [DomainEventId; 3] {
    use linex_application::workflow::queries::{TaskPageSize, TaskQueries, TimelineQuery};

    let events = f
        .second
        .developer_timeline(
            f.source,
            task.id,
            TimelineQuery {
                after: None,
                size: TaskPageSize::new(10).unwrap(),
            },
        )
        .await
        .unwrap();
    let trigger = ExternalId::new("browser-job-verified-trigger").unwrap();
    let item = work_item(f, work_item_key, &trigger);
    let project_revision = project_revision(f, task.project_id).await;
    let mut operations = Vec::with_capacity(3);
    for (id, attempt) in jobs.into_iter().zip([
        AttemptType::Readiness,
        AttemptType::Retry,
        AttemptType::Restart,
    ]) {
        let route = JobRoute {
            organization: f.owner.organization_id(),
            id: DomainEventId::from_uuid(id).unwrap(),
        };
        let job = take(f.first.as_ref(), route).await;
        assert_eq!(job.task.task, task.id);
        assert_eq!(job.kind, TaskJobKind::PrepareAttempt);
        operations.push(
            events
                .items
                .iter()
                .find(|event| event.operational.revision == job.issuing_revision)
                .and_then(|event| event.command)
                .expect("browser operation for the leased job"),
        );
        if attempt == AttemptType::Retry {
            assert!(
                f.second
                    .fail_job(
                        route.manager_context(),
                        job.lease,
                        JobFailure::UnsupportedPayload
                    )
                    .await
                    .unwrap()
            );
        } else {
            let ticket = CurrentTaskTicket {
                item: &item,
                trigger_label: &trigger,
                automation_identity: None,
                project_revision,
                task_revision: job.issuing_revision,
            };
            let mut seed = f.execution(task.id, job.issuing_revision);
            seed.attempt_type = attempt;
            let result = f
                .second
                .complete_preparation(route.manager_context(), job.lease, seed, ticket)
                .await
                .unwrap();
            assert!(
                matches!(
                    (attempt, result),
                    (AttemptType::Readiness, JobCompletion::Stale)
                        | (AttemptType::Restart, JobCompletion::Applied(_))
                ),
                "{attempt:?} settled as {result:?}"
            );
        }
    }
    assert_eq!(
        status(f, task.id).await.lifecycle,
        TaskLifecycle::Provisioning
    );
    operations.try_into().unwrap()
}

pub(super) async fn exact_context(p: &PostgresPersistence, route: JobRoute) -> Tx<'_> {
    let mut tx = crate::context::begin_task_job(&p.pool, route.manager_context(), route)
        .await
        .unwrap();
    sqlx::query("SELECT pg_catalog.set_config('linex.task_job_id',$1,true)")
        .bind(route.id.to_string())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx
}

async fn expire(tx: &mut Tx<'_>, route: JobRoute) {
    let expiry: time::OffsetDateTime = sqlx::query_scalar(
        "UPDATE linex.task_jobs SET lease_started_at=statement_timestamp()-interval '31 seconds',
          lease_until=statement_timestamp()-interval '1 second' WHERE organization_id=$1 AND id=$2 RETURNING lease_until",
    ).bind(route.organization.as_uuid()).bind(route.id.as_uuid()).fetch_one(&mut **tx).await.unwrap();
    sqlx::query(
        "UPDATE linex.task_job_dispatch SET due_at=$3 WHERE organization_id=$1 AND job_id=$2",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .bind(expiry)
    .execute(&mut **tx)
    .await
    .unwrap();
}

async fn job_status(
    p: &PostgresPersistence,
    route: JobRoute,
) -> (i16, Option<String>, Option<String>, Option<i64>) {
    let mut tx = exact_context(p, route).await;
    sqlx::query_as("SELECT attempts,disposition,last_error,result_revision FROM linex.task_jobs WHERE organization_id=$1 AND id=$2")
        .bind(route.organization.as_uuid()).bind(route.id.as_uuid()).fetch_one(&mut *tx).await.unwrap()
}

#[tokio::test]
#[ignore = "spawned by the M4.4 PostgreSQL contract with a specific route"]
async fn claim_child() {
    let id = |name| uuid::Uuid::parse_str(&std::env::var(name).unwrap()).unwrap();
    let route = JobRoute {
        organization: OrganizationId::from_uuid(id("LINEX_TEST_JOB_ORG")).unwrap(),
        id: DomainEventId::from_uuid(id("LINEX_TEST_JOB_ID")).unwrap(),
    };
    let p = setup_contract::pool(&required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL"));
    let lease = take(p.as_ref(), route).await.lease;
    println!("claimed {} {}", lease.owner, lease.fence);
    std::io::stdout().flush().unwrap();
    // The parent kills this process after the durable claim is observed.
    std::future::pending::<()>().await;
}

async fn claim_and_kill(route: JobRoute) -> JobLease {
    tokio::task::spawn_blocking(move || {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["claim_child", "--ignored", "--nocapture"])
            .env("LINEX_TEST_JOB_ORG", route.organization.to_string())
            .env("LINEX_TEST_JOB_ID", route.id.to_string())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut pipe = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        let outcome = loop {
            line.clear();
            if pipe.read_line(&mut line).unwrap() == 0 {
                break None;
            }
            if let Some(value) = line
                .split_whitespace()
                .collect::<Vec<_>>()
                .windows(3)
                .find(|fields| fields[0] == "claimed")
            {
                break Some((
                    DomainEventId::from_uuid(uuid::Uuid::parse_str(value[1]).unwrap()).unwrap(),
                    value[2].parse().unwrap(),
                ));
            }
        };
        child.kill().unwrap_or_default();
        assert!(!child.wait().unwrap().success());
        let (owner, fence) = outcome.expect("child never durably claimed the test job");
        JobLease {
            route,
            owner,
            fence,
        }
    })
    .await
    .unwrap()
}

async fn process_takeover_and_atomic_result(f: &Fixture) {
    let prepared = emit_from_process(f).await;
    let route = prepared.route;
    assert!(
        f.second
            .due_jobs(TaskJobKind::PrepareAttempt)
            .await
            .unwrap()
            .contains(&route)
    );
    let abandoned = claim_and_kill(route).await;
    assert_eq!(abandoned.fence, 1);
    assert_eq!(
        prepared
            .finish(
                f,
                JobLease {
                    owner: DomainEventId::generate(),
                    ..abandoned
                }
            )
            .await
            .unwrap(),
        JobCompletion::LeaseLost
    );

    expire_during_finalization(f, &prepared, abandoned).await;
    let (first, second) = tokio::join!(
        f.first
            .claim_job(route.manager_context(), route, DomainEventId::generate()),
        f.second
            .claim_job(route.manager_context(), route, DomainEventId::generate()),
    );
    let claimed = match (first.unwrap(), second.unwrap()) {
        (Some(job), None) | (None, Some(job)) => job,
        outcome => panic!("expected one owner, got {outcome:?}"),
    };
    assert_eq!(claimed.lease.fence, 2);
    for reason in [JobFailure::Unavailable, JobFailure::Released] {
        assert!(
            !f.first
                .fail_job(route.manager_context(), abandoned, reason)
                .await
                .unwrap()
        );
    }
    assert!(
        !f.first
            .renew_job(route.manager_context(), abandoned)
            .await
            .unwrap()
    );
    assert_eq!(
        prepared.finish(f, abandoned).await.unwrap(),
        JobCompletion::LeaseLost
    );

    let mut ddl = migration_connection(&f.migration).await;
    ddl.execute("ALTER TABLE linex.task_job_dispatch ADD CONSTRAINT test_skip_completion CHECK (due_at IS NOT NULL) NOT VALID")
        .await.unwrap();
    assert!(prepared.finish(f, claimed.lease).await.is_err());
    assert_eq!(status(f, prepared.current.id).await, prepared.current);
    assert_eq!(
        intent_count(f, prepared.current.id, "provision_worker").await,
        0
    );
    assert_eq!(
        job_status(f.first.as_ref(), route).await,
        (2, None, Some("lease_expired".into()), None)
    );
    ddl.execute("ALTER TABLE linex.task_job_dispatch DROP CONSTRAINT test_skip_completion")
        .await
        .unwrap();

    let finish = prepared.finish(f, claimed.lease).await.unwrap();
    let JobCompletion::Applied(revision) = finish else {
        panic!("expected workflow transition, got {finish:?}");
    };
    assert_eq!(
        job_status(f.first.as_ref(), route).await,
        (2, Some("completed".into()), None, Some(revision.get()))
    );
    assert_eq!(
        status(f, prepared.current.id).await.lifecycle,
        TaskLifecycle::Provisioning
    );
    assert_eq!(
        intent_count(f, prepared.current.id, "provision_worker").await,
        1
    );
    assert_eq!(
        prepared.finish(f, claimed.lease).await.unwrap(),
        JobCompletion::LeaseLost
    );
}

async fn expire_during_finalization(f: &Fixture, prepared: &Prepared, lease: JobLease) {
    let late = expire_while_job_waits(f, prepared.route, prepared.finish(f, lease)).await;
    assert_eq!(late.unwrap(), JobCompletion::LeaseLost);
    assert_eq!(status(f, prepared.current.id).await, prepared.current);
    assert_eq!(
        intent_count(f, prepared.current.id, "provision_worker").await,
        0
    );
}

async fn expire_while_job_waits<T: Debug>(
    f: &Fixture,
    route: JobRoute,
    operation: impl Future<Output = T>,
) -> T {
    let mut tx = exact_context(f.first.as_ref(), route).await;
    let holder_pid: i32 = sqlx::query_scalar(
        "SELECT pg_backend_pid() FROM linex.task_jobs WHERE organization_id=$1 AND id=$2 FOR UPDATE",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let mut observer = f.first.pool.acquire().await.unwrap();
    let waiting = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database()
                  AND wait_event_type='Lock' AND $1=ANY(pg_blocking_pids(pid)))",
            )
            .bind(holder_pid)
            .fetch_one(&mut *observer)
            .await
            .unwrap();
            if blocked {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    tokio::pin!(operation);
    tokio::select! {
        result = &mut operation => panic!("job operation completed before waiting for its row lock: {result:?}"),
        result = waiting => result.expect("second pool did not wait for the fixture's job row lock"),
    }
    expire(&mut tx, route).await;
    tx.commit().await.unwrap();
    operation.await
}

async fn renewal_and_retry(f: &Fixture) {
    let left = prepare_task(f, "m44-expiry-and-retry", f.grant).await;
    let right = prepare_task(f, "m44-separate-concurrent", f.grant).await;
    let (first, independent) = tokio::join!(
        take(f.first.as_ref(), left.route),
        take(f.second.as_ref(), right.route)
    );
    assert_eq!(first.lease.fence, 1);
    assert_eq!(independent.lease.fence, 1);
    let route = left.route;
    // Renewal waits on the old lease's row, then finds database time past expiry.
    let renew = f.second.renew_job(route.manager_context(), first.lease);
    assert!(!expire_while_job_waits(f, route, renew).await.unwrap());
    let mut current = take(f.second.as_ref(), route).await;
    assert_eq!(current.lease.fence, 2);
    assert!(
        f.first
            .renew_job(route.manager_context(), current.lease)
            .await
            .unwrap()
    );
    for attempt in 2..=5 {
        assert_eq!(current.lease.fence, i64::from(attempt));
        assert!(
            f.first
                .fail_job(
                    route.manager_context(),
                    current.lease,
                    JobFailure::Unavailable
                )
                .await
                .unwrap()
        );
        assert!(
            f.second
                .claim_job(route.manager_context(), route, DomainEventId::generate())
                .await
                .unwrap()
                .is_none()
        );
        if attempt != 5 {
            make_due(f, route).await;
            current = take(f.second.as_ref(), route).await;
        }
    }
    assert_eq!(
        job_status(f.first.as_ref(), route).await,
        (
            5,
            Some("dead_letter".into()),
            Some("unavailable".into()),
            None
        )
    );
    assert!(
        f.first
            .fail_job(
                right.route.manager_context(),
                independent.lease,
                JobFailure::Released
            )
            .await
            .unwrap()
    );
    assert_eq!(take(f.second.as_ref(), right.route).await.lease.fence, 2);
}

async fn make_due(f: &Fixture, route: JobRoute) {
    let mut tx = exact_context(f.first.as_ref(), route).await;
    let when: time::OffsetDateTime = sqlx::query_scalar(
        "UPDATE linex.task_jobs SET available_at=statement_timestamp() WHERE organization_id=$1 AND id=$2 RETURNING available_at",
    ).bind(route.organization.as_uuid()).bind(route.id.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    sqlx::query(
        "UPDATE linex.task_job_dispatch SET due_at=$3 WHERE organization_id=$1 AND job_id=$2",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .bind(when)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

async fn invalid_versions_and_isolation(f: &Fixture) {
    let prepared = prepare_task(f, "m44-unknown-payload", f.grant).await;
    let route = prepared.route;
    let foreign = JobRoute {
        organization: f.other.organization_id(),
        ..route
    };
    assert!(
        f.second
            .claim_job(
                foreign.manager_context(),
                foreign,
                DomainEventId::generate()
            )
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        f.second
            .claim_job(foreign.manager_context(), route, DomainEventId::generate())
            .await
            .is_err()
    );

    let mut dispatch = crate::context::begin_task_job_dispatch(&f.second.pool)
        .await
        .unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.task_jobs")
        .fetch_one(&mut *dispatch)
        .await
        .unwrap();
    assert_eq!(count, 0);

    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.task_job_dispatch")
        .fetch_one(&mut *dispatch)
        .await
        .unwrap();
    assert!(count > 0);
    assert_eq!(
        sqlx::query("UPDATE linex.task_job_dispatch SET due_at=NULL WHERE job_id=$1")
            .bind(route.id.as_uuid())
            .execute(&mut *dispatch)
            .await
            .unwrap()
            .rows_affected(),
        0
    );
    dispatch.commit().await.unwrap();

    let mut scoped = exact_context(f.first.as_ref(), route).await;
    let (jobs, tasks): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM linex.task_jobs),(SELECT count(*) FROM linex.tasks)",
    )
    .fetch_one(&mut *scoped)
    .await
    .unwrap();
    assert_eq!((jobs, tasks), (1, 0));
    scoped.commit().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.task_jobs")
        .fetch_one(&f.first.pool)
        .await
        .unwrap();
    assert_eq!(count, 0);

    assert_issuer_references(f, route).await;
    let mut connection = migration_connection(&f.migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.task_jobs NO FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("UPDATE linex.task_jobs SET payload_version=2 WHERE id=$1")
        .bind(route.id.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.execute("ALTER TABLE linex.task_jobs FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(
        f.second
            .claim_job(route.manager_context(), route, DomainEventId::generate())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        job_status(f.first.as_ref(), route).await,
        (
            0,
            Some("dead_letter".into()),
            Some("unsupported_payload".into()),
            None
        )
    );
}

async fn assert_issuer_references(f: &Fixture, route: JobRoute) {
    let mut connection = migration_connection(&f.migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.task_jobs NO FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let other_execution: uuid::Uuid = sqlx::query_scalar(
        "SELECT execution_id FROM linex.task_jobs WHERE kind='provision_worker' LIMIT 1",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    for (project, execution) in [
        (f.foreign.scope().project_id().map(ProjectId::as_uuid), None),
        (None, Some(other_execution)),
    ] {
        let mut check = tx.begin().await.unwrap();
        let error = sqlx::query(
            "UPDATE linex.task_jobs SET project_id=COALESCE($2,project_id),
             execution_id=COALESCE($3,execution_id) WHERE id=$1",
        )
        .bind(route.id.as_uuid())
        .bind(project)
        .bind(execution)
        .execute(&mut *check)
        .await
        .unwrap_err();
        assert_eq!(
            error.as_database_error().unwrap().code().as_deref(),
            Some("23503")
        );
        check.rollback().await.unwrap();
    }
    tx.rollback().await.unwrap();
}

async fn started_job(f: &Fixture, key: &str) -> (TaskStatus, ClaimedTaskJob) {
    let prepared = prepare_task(f, key, f.grant).await;
    let job = take(f.first.as_ref(), prepared.route).await;
    assert!(matches!(
        prepared.finish(f, job.lease).await.unwrap(),
        JobCompletion::Applied(_)
    ));
    let current = status(f, prepared.current.id).await;
    let provision = intent(f, current.id, TaskJobKind::ProvisionWorker).await;
    (current, take(f.second.as_ref(), provision).await)
}

async fn bound_execution(f: &Fixture, job: ClaimedTaskJob) -> BoundExecution {
    let execution = job.execution.unwrap();
    BoundExecution {
        execution,
        expected: f
            .first
            .reconstruct_execution(f.source, job.task.task, execution)
            .await
            .unwrap()
            .into(),
    }
}

async fn report_failure(
    f: &Fixture,
    job: ClaimedTaskJob,
    binding: BoundExecution,
) -> Result<JobCompletion, WorkflowFailure> {
    f.first
        .complete_execution(
            job.lease.route.manager_context(),
            job.lease,
            binding,
            VerifiedExecutionFact::Failed(
                linex_domain::workflow::task::ExecutionFailure::Provisioning,
            ),
        )
        .await
}

async fn execution_fencing_and_cleanup(f: &Fixture) {
    let (active, job) = started_job(f, "m44-cancel-active").await;
    let binding = bound_execution(f, job).await;
    assert!(
        report_failure(
            f,
            job,
            BoundExecution {
                execution: ExecutionId::generate(),
                ..binding
            }
        )
        .await
        .is_err()
    );
    let canceled = cancel(f, active, "m44-cancel-active-command").await;
    assert_eq!(canceled.lifecycle, TaskLifecycle::Canceling);
    assert_eq!(
        report_failure(f, job, binding).await.unwrap(),
        JobCompletion::Stale
    );
    assert_eq!(intent_count(f, active.id, "prepare_attempt").await, 1);
    let route = intent(f, active.id, TaskJobKind::CleanupWorker).await;
    let cleanup = take(f.second.as_ref(), route).await;
    assert!(matches!(
        f.first
            .complete_cleanup(route.manager_context(), cleanup.lease)
            .await
            .unwrap(),
        JobCompletion::Applied(_)
    ));
    assert_eq!(
        status(f, active.id).await.lifecycle,
        TaskLifecycle::Canceled
    );

    let (active, job) = started_job(f, "m44-execution-fence").await;
    let original = bound_execution(f, job).await;
    let previous = f
        .first
        .reconstruct_execution(f.source, active.id, original.execution)
        .await
        .unwrap();
    let assigned = f
        .append(
            active.id,
            original.execution,
            previous,
            ExecutionAppend::Epoch {
                id: DomainEventId::generate(),
                revoked: false,
            },
        )
        .await;
    assert!(assigned.fence > previous.fence);
    assert_eq!(
        report_failure(f, job, original).await.unwrap(),
        JobCompletion::Stale
    );
    assert_eq!(
        status(f, active.id).await.lifecycle,
        TaskLifecycle::Provisioning
    );
    assert_eq!(intent_count(f, active.id, "prepare_attempt").await, 1);
}

async fn revoked_actor(f: &Fixture) {
    let membership = f
        .first
        .add_membership_as_owner(
            f.owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("w-member@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(101),
            },
        )
        .await
        .unwrap()
        .membership;
    let roles = authorize_project::<ManageProjectRoleAssignments>(
        f.first.as_ref(),
        f.user,
        f.config.scope().project_id().unwrap(),
    )
    .await
    .unwrap();
    let developer = f
        .first
        .add_project_role(
            roles,
            None,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: membership.id,
                role: ProjectRole::Developer,
                idempotency: test_idempotency(102),
            },
        )
        .await
        .unwrap()
        .assignment;
    let grant = authorize_project::<StartTask>(
        f.first.as_ref(),
        f.member,
        f.config.scope().project_id().unwrap(),
    )
    .await
    .unwrap();
    let prepared = prepare_task(f, "m44-revoked", grant).await;
    let job = take(f.first.as_ref(), prepared.route).await;
    f.second
        .change_project_role(
            roles,
            None,
            developer.id,
            developer.revision,
            ProjectRole::Viewer,
        )
        .await
        .unwrap();
    assert!(matches!(
        prepared.finish(f, job.lease).await.unwrap(),
        JobCompletion::Applied(_)
    ));
    assert_eq!(
        intent_count(f, prepared.current.id, "provision_worker").await,
        0
    );
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let reason: String = sqlx::query_scalar(
        "SELECT reason_code FROM linex.task_events WHERE task_id=$1 ORDER BY revision DESC LIMIT 1",
    )
    .bind(prepared.current.id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(reason, "forbidden");
}

async fn actor_and_lifecycle_barriers(f: &Fixture) {
    revoked_actor(f).await;
    let (active, leased_progress) = started_job(f, "m44-live-through-disable").await;
    let binding = bound_execution(f, leased_progress).await;
    let pending = prepare_task(f, "m44-disable-pending", f.grant).await;
    let leased = prepare_task(f, "m44-disable-leased", f.grant).await;
    let lease = take(f.first.as_ref(), leased.route).await.lease;
    ProjectRepository::transition(
        f.second.as_ref(),
        f.config,
        TransitionProjectCommand {
            expected: leased.project_revision,
            transition: ProjectTransition::Disable,
            typed_name: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(status(f, active.id).await, active);
    assert_eq!(
        pending
            .finish(f, take(f.second.as_ref(), pending.route).await.lease)
            .await
            .unwrap(),
        JobCompletion::Stale
    );
    assert_eq!(leased.finish(f, lease).await.unwrap(), JobCompletion::Stale);

    let project = ProjectRepository::configuration(f.first.as_ref(), f.config)
        .await
        .unwrap()
        .project;
    ProjectRepository::delete(
        f.first.as_ref(),
        f.owner,
        project.id,
        TransitionProjectCommand {
            expected: project.revision,
            transition: ProjectTransition::Delete,
            typed_name: Some(project.name.as_str().to_owned()),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        report_failure(f, leased_progress, binding).await.unwrap(),
        JobCompletion::Stale
    );
    finish_hidden_cleanup(f, leased_progress.execution.unwrap()).await;
}

async fn finish_hidden_cleanup(f: &Fixture, execution: ExecutionId) {
    let mut seen = false;
    for route in f.second.due_jobs(TaskJobKind::CleanupWorker).await.unwrap() {
        let job = take(f.second.as_ref(), route).await;
        assert_eq!(
            f.first
                .complete_cleanup(route.manager_context(), job.lease)
                .await
                .unwrap(),
            JobCompletion::Completed
        );
        assert_eq!(
            job_status(f.first.as_ref(), route).await.1.as_deref(),
            Some("completed")
        );
        seen |= job.execution == Some(execution);
    }
    assert!(seen, "exact hidden cleanup obligation was recovered");
}

async fn organization_barrier(f: &Fixture) {
    let (_, active) = started_job(f, "m44-suspend-live").await;
    let binding = bound_execution(f, active).await;
    let pending = prepare_task(f, "m44-suspend-pending", f.grant).await;
    let leased = prepare_task(f, "m44-suspend-leased", f.grant).await;
    let lease = take(f.first.as_ref(), leased.route).await.lease;
    let reason = AdministrativeReason::new("Synthetic job suspension").unwrap();
    let org = f
        .first
        .get_admin_organization(f.scoped_admin, &reason)
        .await
        .unwrap();
    let suspended = f
        .second
        .transition_organization(
            f.scoped_admin,
            &reason,
            org.revision,
            OrganizationState::Suspended,
        )
        .await
        .unwrap();
    assert_eq!(
        pending
            .finish(f, take(f.second.as_ref(), pending.route).await.lease)
            .await
            .unwrap(),
        JobCompletion::Stale
    );
    assert_eq!(leased.finish(f, lease).await.unwrap(), JobCompletion::Stale);
    assert_eq!(
        report_failure(f, active, binding).await.unwrap(),
        JobCompletion::Stale
    );
    finish_hidden_cleanup(f, binding.execution).await;
    f.second
        .transition_organization(
            f.scoped_admin,
            &reason,
            suspended.revision,
            OrganizationState::Active,
        )
        .await
        .unwrap();
}

#[allow(
    clippy::too_many_lines,
    reason = "shared scale setup proves the exact schema-18 upgrade and unforced due and reclaim plans"
)]
async fn backfill_and_unforced_plans(f: &Fixture) {
    let queued = new_task(f, "m44-old-intent").await;
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let route = JobRoute {
        organization: f.owner.organization_id(),
        id: DomainEventId::generate(),
    };
    sqlx::query(
        "INSERT INTO linex.task_transition_intents
         (id,organization_id,project_id,task_id,task_revision,kind,available_at,attempt_type,settings_number,branch_lineage_id)
         VALUES($1,$2,$3,$4,$5,'prepare_attempt',clock_timestamp(),'readiness',$6,$7)",
    ).bind(route.id.as_uuid()).bind(route.organization.as_uuid()).bind(queued.project_id.as_uuid())
        .bind(queued.id.as_uuid()).bind(queued.revision.get()).bind(f.number.get())
        .bind(DomainEventId::generate().as_uuid()).execute(&mut *tx).await.unwrap();
    let outbound = DomainEventId::generate();
    sqlx::query(
        "INSERT INTO linex.task_transition_intents
         (id,organization_id,project_id,task_id,task_revision,kind,available_at)
         VALUES($1,$2,$3,$4,$5,'plane_running',clock_timestamp())",
    )
    .bind(outbound.as_uuid())
    .bind(route.organization.as_uuid())
    .bind(queued.project_id.as_uuid())
    .bind(queued.id.as_uuid())
    .bind(queued.revision.get())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();

    seed_retained_intents(f, queued).await;
    migrate(
        &required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL"),
        &f.migration,
    )
    .await;
    let mut connection = migration_connection(&f.migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.task_jobs NO FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.task_jobs")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(count, 10_001);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.task_jobs WHERE id=$1")
        .bind(outbound.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(count, 0);
    tx.execute(
        "ALTER TABLE linex.task_jobs FORCE ROW LEVEL SECURITY;
         ANALYZE linex.task_jobs;
         ANALYZE linex.task_job_dispatch",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let first = take(f.first.as_ref(), route).await;
    let mut tx = exact_context(f.first.as_ref(), route).await;
    expire(&mut tx, route).await;
    let plan: Vec<String> = sqlx::query_scalar(
        "EXPLAIN SELECT project_id,task_id,task_revision,execution_id,kind,payload_version,attempts
         FROM linex.task_jobs WHERE organization_id=$1 AND id=$2 AND disposition IS NULL
         AND COALESCE(lease_until,available_at)<=clock_timestamp() FOR UPDATE SKIP LOCKED",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    assert!(
        plan.join("\n").contains("Index Scan")
            && !plan.join("\n").contains("Seq Scan on task_jobs"),
        "{plan:?}"
    );
    tx.commit().await.unwrap();

    let mut dispatch = crate::context::begin_task_job_dispatch(&f.second.pool)
        .await
        .unwrap();
    let plan: Vec<String> = sqlx::query_scalar(
        "EXPLAIN SELECT organization_id,job_id FROM linex.task_job_dispatch
         WHERE kind=$1 AND due_at<=statement_timestamp()
         ORDER BY due_at,priority DESC,job_id LIMIT $2",
    )
    .bind("prepare_attempt")
    .bind(16_i64)
    .fetch_all(&mut *dispatch)
    .await
    .unwrap();
    assert!(
        plan.join("\n").contains("task_job_dispatch_due"),
        "{plan:?}"
    );
    dispatch.commit().await.unwrap();
    assert_eq!(
        f.second
            .due_jobs(TaskJobKind::PrepareAttempt)
            .await
            .unwrap(),
        vec![route]
    );
    let recovered = take(f.second.as_ref(), route).await;
    assert_eq!(recovered.task.task, queued.id);
    assert_eq!(recovered.issuing_revision, queued.revision);
    assert_eq!(recovered.lease.fence, first.lease.fence + 1);
}

async fn emit_from_process(f: &Fixture) -> Prepared {
    let key = "m44-process-death";
    let queued = new_task(f, key).await;
    let trigger = ExternalId::new("job-verified-trigger").unwrap();
    let item = work_item(f, key, &trigger);
    let project_revision = project_revision(f, queued.project_id).await;
    let fields = [
        ("LINEX_TEST_JOB_ACTOR", f.user.user_id().to_string()),
        ("LINEX_TEST_JOB_PROJECT", queued.project_id.to_string()),
        ("LINEX_TEST_JOB_TASK", queued.id.to_string()),
        (
            "LINEX_TEST_JOB_PROJECT_REVISION",
            project_revision.get().to_string(),
        ),
        ("LINEX_TEST_JOB_ORG", f.owner.organization_id().to_string()),
        (
            "LINEX_TEST_JOB_CONNECTION",
            f.mappings.plane_connection_id.to_string(),
        ),
        (
            "LINEX_TEST_JOB_NAMESPACE",
            item.resource.scope.namespace.as_str().to_owned(),
        ),
    ];
    let status = tokio::task::spawn_blocking(move || {
        Command::new(std::env::current_exe().unwrap())
            .args(["emit_child", "--ignored", "--nocapture"])
            .envs(fields)
            .status()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(
        status.success(),
        "issuing process did not commit the intent"
    );
    Prepared {
        current: self::status(f, queued.id).await,
        route: intent(f, queued.id, TaskJobKind::PrepareAttempt).await,
        item,
        trigger,
        project_revision,
    }
}

#[tokio::test]
#[ignore = "spawned by the M4.4 PostgreSQL contract to commit an intent before exiting"]
async fn emit_child() {
    fn input(name: &str) -> String {
        std::env::var(name).unwrap()
    }
    let p = setup_contract::pool(&required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL"));
    let actor = AuthenticatedUserContext::from_authenticated_session(
        input("LINEX_TEST_JOB_ACTOR").parse().unwrap(),
        CorrelationId::generate(),
    );
    let project = input("LINEX_TEST_JOB_PROJECT").parse().unwrap();
    let view = authorize_project::<ViewProjectOperationalStatus>(p.as_ref(), actor, project)
        .await
        .unwrap();
    let grant = authorize_project::<StartTask>(p.as_ref(), actor, project)
        .await
        .unwrap();
    let queued = p
        .task_status(view, input("LINEX_TEST_JOB_TASK").parse().unwrap())
        .await
        .unwrap();
    let trigger_label = ExternalId::new("job-verified-trigger").unwrap();
    let item = WorkItem {
        resource: Resource {
            scope: ResourceScope {
                organization_id: input("LINEX_TEST_JOB_ORG").parse().unwrap(),
                connection_id: input("LINEX_TEST_JOB_CONNECTION").parse().unwrap(),
                namespace: ExternalId::new(input("LINEX_TEST_JOB_NAMESPACE")).unwrap(),
            },
            id: ExternalId::new("m44-process-death").unwrap(),
        },
        title: UntrustedText::new("Independent synthetic ticket").unwrap(),
        list_metadata: linex_application::workflow::queries::TicketListMetadata::default(),
        description: Some(UntrustedText::new("Synthetic description").unwrap()),
        labels: vec![trigger_label.clone()],
        assignees: vec![],
        state: WorkItemState::Open,
        observation: ObservationIdentity {
            delivery_id: None,
            resource_version: None,
            provider_updated_at: None,
        },
    };
    execute_command(
        p.as_ref(),
        grant,
        command(queued, TaskCommandKind::Continue, "m44-process-death"),
        CommandFacts {
            branch: BranchRecovery::NoRetainedBranch,
            ticket: Some(CurrentTaskTicket {
                item: &item,
                trigger_label: &trigger_label,
                automation_identity: None,
                project_revision: Revision::new(
                    input("LINEX_TEST_JOB_PROJECT_REVISION").parse().unwrap(),
                )
                .unwrap(),
                task_revision: queued.revision,
            }),
        },
    )
    .await
    .unwrap();
}

async fn automatic_task_retry(f: &Fixture) {
    let key = "m44-automatic-retry";
    let (active, provision) = started_job(f, key).await;
    let prior = bound_execution(f, provision).await;
    assert!(matches!(
        report_failure(f, provision, prior).await.unwrap(),
        JobCompletion::Applied(_)
    ));
    let current = status(f, active.id).await;
    assert_eq!(current.lifecycle, TaskLifecycle::RevisionQueued);
    let route = intent(f, current.id, TaskJobKind::PrepareAttempt).await;
    assert!(
        f.second
            .claim_job(route.manager_context(), route, DomainEventId::generate())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        report_failure(f, provision, prior).await.unwrap(),
        JobCompletion::LeaseLost
    );

    // Advance the test's durable clock fixtures together. A new delivery
    // lease alone cannot bypass the preparation intent's own backoff.
    let mut connection = migration_connection(&f.migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute(
        "ALTER TABLE linex.task_transition_intents NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_jobs NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_job_dispatch NO FORCE ROW LEVEL SECURITY",
    )
    .await
    .unwrap();
    sqlx::query(
        "WITH intent AS (
             UPDATE linex.task_transition_intents SET available_at=transaction_timestamp()
             WHERE id=$1 RETURNING organization_id,id,available_at
         ), job AS (
             UPDATE linex.task_jobs j SET available_at=i.available_at FROM intent i
             WHERE (j.organization_id,j.id)=(i.organization_id,i.id)
             RETURNING j.organization_id,j.id,j.available_at
         )
         UPDATE linex.task_job_dispatch q SET due_at=j.available_at FROM job j
         WHERE (q.organization_id,q.job_id)=(j.organization_id,j.id)",
    )
    .bind(route.id.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.execute(
        "ALTER TABLE linex.task_transition_intents FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_jobs FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_job_dispatch FORCE ROW LEVEL SECURITY",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let retry = take(f.second.as_ref(), route).await;
    assert_eq!(retry.execution, Some(prior.execution));
    let mut seed = f.execution(current.id, current.revision);
    seed.attempt_type = AttemptType::Retry;
    let replacement = seed.id;
    let trigger = ExternalId::new("job-verified-trigger").unwrap();
    let item = work_item(f, key, &trigger);
    assert!(matches!(
        f.second
            .complete_preparation(
                route.manager_context(),
                retry.lease,
                seed,
                CurrentTaskTicket {
                    item: &item,
                    trigger_label: &trigger,
                    automation_identity: None,
                    project_revision: project_revision(f, current.project_id).await,
                    task_revision: current.revision,
                }
            )
            .await
            .unwrap(),
        JobCompletion::Applied(_)
    ));
    assert_eq!(
        f.first
            .reconstruct_execution(f.source, active.id, prior.execution)
            .await
            .unwrap()
            .phase,
        ExecutionPhase::Failed
    );
    assert_eq!(
        f.first
            .reconstruct_execution(f.source, active.id, replacement)
            .await
            .unwrap()
            .phase,
        ExecutionPhase::Pending
    );
    assert_eq!(intent_count(f, active.id, "provision_worker").await, 2);
}

async fn seed_retained_intents(f: &Fixture, from: TaskStatus) {
    let mut connection = migration_connection(&f.migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute(
        "ALTER TABLE linex.tasks NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_events NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_transition_intents NO FORCE ROW LEVEL SECURITY",
    )
    .await
    .unwrap();
    sqlx::query(
        "WITH retained AS (
             INSERT INTO linex.tasks
             (id,organization_id,project_id,plane_connection_id,plane_discovery_id,
              plane_workspace,plane_project_id,plane_work_item_id,settings_revision_id,
              settings_number,lifecycle_state,scheduling_status,revision,created_at,updated_at)
             SELECT uuidv7(),t.organization_id,t.project_id,t.plane_connection_id,t.plane_discovery_id,
                    t.plane_workspace,t.plane_project_id,'m44-plan-fixture-'||n,t.settings_revision_id,
                    t.settings_number,'canceled','not_applicable',1,transaction_timestamp(),transaction_timestamp()
             FROM linex.tasks t CROSS JOIN generate_series(1,10000) n WHERE t.id=$1
             RETURNING organization_id,project_id,id,revision,settings_number
         ), issued AS (
             INSERT INTO linex.task_events
             (id,organization_id,project_id,task_id,revision,lifecycle_state,scheduling_status,
              origin,reason_code,correlation_id,recorded_at)
             SELECT uuidv7(),organization_id,project_id,id,revision,'canceled','not_applicable',
                    'manager','scale_fixture',$2,transaction_timestamp()
             FROM retained RETURNING task_id
         )
         INSERT INTO linex.task_transition_intents
         (id,organization_id,project_id,task_id,task_revision,kind,available_at,
          attempt_type,settings_number,branch_lineage_id)
         SELECT uuidv7(),r.organization_id,r.project_id,r.id,r.revision,'prepare_attempt',
                transaction_timestamp()+interval '1 day','readiness',r.settings_number,uuidv7()
         FROM retained r JOIN issued i ON i.task_id=r.id",
    ).bind(from.id.as_uuid()).bind(CorrelationId::generate().as_uuid())
        .execute(&mut *tx).await.unwrap();
    tx.execute(
        "SET CONSTRAINTS ALL IMMEDIATE;
         ALTER TABLE linex.tasks FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_events FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_transition_intents FORCE ROW LEVEL SECURITY",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
}
