//! Manager lifecycle for the worker-free M4.4 cleanup consumer.

use std::{sync::Arc, time::Duration};

use linex_application::workflow::{
    WorkflowFailure,
    jobs::{JobFailure, TaskJobKind, TaskJobRepository},
};
use linex_domain::DomainEventId;
use linex_persistence_postgres::PostgresPersistence;
use tokio::{sync::watch, time};

const POLL_INTERVAL: Duration = Duration::from_secs(2);
const DRAIN_LIMIT: Duration = Duration::from_secs(5);

pub(super) async fn run(repository: Arc<PostgresPersistence>, stop: watch::Receiver<bool>) {
    run_cleanup(repository.as_ref(), stop, DRAIN_LIMIT).await;
}

async fn run_cleanup(
    repository: &impl TaskJobRepository,
    mut stop: watch::Receiver<bool>,
    drain_limit: Duration,
) {
    let owner = DomainEventId::generate();
    let mut interval = time::interval(POLL_INTERVAL);
    interval.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    while !stopping(&stop) {
        tokio::select! {
            biased;
            _ = stop.changed() => return,
            _ = interval.tick() => {}
        }
        let routes = tokio::select! {
            biased;
            _ = stop.changed() => return,
            result = repository.due_jobs(TaskJobKind::CleanupWorker) => match result {
                Ok(routes) => routes,
                Err(error) => {
                    log_error(error);
                    continue;
                }
            }
        };
        for route in routes {
            if stopping(&stop) {
                return;
            }
            let context = route.manager_context();
            let job = tokio::select! {
                biased;
                _ = stop.changed() => return,
                result = repository.claim_job(context, route, owner) => match result {
                    Ok(Some(job)) => job,
                    Ok(None) => continue,
                    Err(error) => {
                        log_error(error);
                        continue;
                    }
                }
            };
            let result = if stopping(&stop) {
                // No handler started. This lease has no uncertain outcome.
                time::timeout(
                    drain_limit,
                    repository.fail_job(context, job.lease, JobFailure::Released),
                )
                .await
                .map(|result| result.map(|_| ()))
            } else {
                // One short, database-only operation is drained. A timeout may
                // have crossed commit, so recovery uses durable lease expiry.
                time::timeout(drain_limit, async {
                    if let Err(error) = repository.complete_cleanup(context, job.lease).await {
                        log_error(error);
                        repository
                            .fail_job(context, job.lease, JobFailure::Unavailable)
                            .await?;
                    }
                    Ok(())
                })
                .await
            };
            match result {
                Ok(Ok(())) => {}
                Ok(Err(error)) => log_error(error),
                Err(_) => tracing::debug!(target: "linex_manager", "task_job_drain_timeout"),
            }
        }
    }
}

fn stopping(stop: &watch::Receiver<bool>) -> bool {
    *stop.borrow() || stop.has_changed().is_err()
}

fn log_error(error: WorkflowFailure) {
    tracing::debug!(target: "linex_manager", category = ?error, "task_job_poll_failed");
}

pub(super) async fn reconcile_codex(
    repository: Arc<PostgresPersistence>,
    mut stop: watch::Receiver<bool>,
) {
    let mut interval = time::interval(POLL_INTERVAL);
    interval.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    while !stopping(&stop) {
        tokio::select! {
            biased;
            _ = stop.changed() => return,
            _ = interval.tick() => {}
        }
        tokio::select! {
            biased;
            _ = stop.changed() => return,
            result = time::timeout(DRAIN_LIMIT, repository.reconcile_codex_queue()) => match result {
                Ok(Ok(())) => {}
                Ok(Err(error)) => log_error(error),
                Err(_) => tracing::debug!(target: "linex_manager", "codex_queue_reconciliation_timeout"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use linex_application::{
        BoxFuture, TenantContext,
        workflow::{
            ExecutionSeed,
            jobs::{ClaimedTaskJob, ExecutionJobInput, JobCompletion, JobLease, JobRoute},
            transitions::{BoundExecution, CurrentTaskTicket, TaskRoute, VerifiedExecutionFact},
        },
    };
    use linex_domain::{OrganizationId, ProjectId, Revision, TaskId};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;

    #[derive(Default)]
    struct CleanupFixture {
        claimed: AtomicUsize,
        failed: AtomicUsize,
        completed: AtomicUsize,
        entered: Notify,
        resume: Notify,
    }

    impl TaskJobRepository for CleanupFixture {
        fn due_jobs(
            &self,
            kind: TaskJobKind,
        ) -> BoxFuture<'_, Result<Vec<JobRoute>, WorkflowFailure>> {
            Box::pin(async move {
                assert_eq!(kind, TaskJobKind::CleanupWorker);
                let organization = OrganizationId::generate();
                Ok((0..2)
                    .map(|_| JobRoute {
                        organization,
                        id: DomainEventId::generate(),
                    })
                    .collect())
            })
        }

        fn claim_job(
            &self,
            _: TenantContext,
            route: JobRoute,
            owner: DomainEventId,
        ) -> BoxFuture<'_, Result<Option<ClaimedTaskJob>, WorkflowFailure>> {
            Box::pin(async move {
                self.claimed.fetch_add(1, Ordering::SeqCst);
                Ok(Some(ClaimedTaskJob {
                    lease: JobLease {
                        route,
                        owner,
                        fence: 1,
                    },
                    kind: TaskJobKind::CleanupWorker,
                    task: TaskRoute {
                        organization: route.organization,
                        project: ProjectId::generate(),
                        task: TaskId::generate(),
                    },
                    issuing_revision: Revision::new(1).unwrap(),
                    execution: None,
                }))
            })
        }

        fn complete_cleanup(
            &self,
            _: TenantContext,
            _: JobLease,
        ) -> BoxFuture<'_, Result<JobCompletion, WorkflowFailure>> {
            Box::pin(async {
                self.entered.notify_one();
                self.resume.notified().await;
                self.completed.fetch_add(1, Ordering::SeqCst);
                Ok(JobCompletion::Completed)
            })
        }

        fn cleanup_reservation(
            &self,
            _: TenantContext,
            _: JobLease,
        ) -> BoxFuture<'_, Result<Option<DomainEventId>, WorkflowFailure>> {
            panic!("the worker-free cleanup consumer does not inspect reservations")
        }

        fn fail_job(
            &self,
            _: TenantContext,
            _: JobLease,
            _: JobFailure,
        ) -> BoxFuture<'_, Result<bool, WorkflowFailure>> {
            Box::pin(async {
                self.failed.fetch_add(1, Ordering::SeqCst);
                Ok(true)
            })
        }

        fn renew_job(
            &self,
            _: TenantContext,
            _: JobLease,
        ) -> BoxFuture<'_, Result<bool, WorkflowFailure>> {
            panic!("cleanup polling does not renew")
        }

        fn execution_input(
            &self,
            _: TenantContext,
            _: JobLease,
        ) -> BoxFuture<'_, Result<Option<ExecutionJobInput>, WorkflowFailure>> {
            panic!("cleanup polling does not read execution inputs")
        }

        fn complete_preparation<'a>(
            &'a self,
            _: TenantContext,
            _: JobLease,
            _: ExecutionSeed,
            _: CurrentTaskTicket<'a>,
        ) -> BoxFuture<'a, Result<JobCompletion, WorkflowFailure>> {
            panic!("cleanup polling does not handle preparation")
        }

        fn complete_execution(
            &self,
            _: TenantContext,
            _: JobLease,
            _: BoundExecution,
            _: VerifiedExecutionFact,
        ) -> BoxFuture<'_, Result<JobCompletion, WorkflowFailure>> {
            panic!("cleanup polling does not handle execution")
        }

        fn complete_reserved_checkout(
            &self,
            _: TenantContext,
            _: JobLease,
            _: BoundExecution,
        ) -> BoxFuture<'_, Result<JobCompletion, WorkflowFailure>> {
            panic!("cleanup polling does not handle checkout")
        }
    }

    #[tokio::test]
    async fn shutdown_stops_claiming_and_drains_or_expires_current_work() {
        for (drain_limit, permit_completion) in
            [(Duration::from_secs(1), true), (Duration::ZERO, false)]
        {
            let fixture = CleanupFixture::default();
            let (stop, stopped) = watch::channel(false);
            let steer = async {
                fixture.entered.notified().await;
                stop.send(true).unwrap();
                if permit_completion {
                    fixture.resume.notify_one();
                }
            };
            time::timeout(Duration::from_secs(2), async {
                tokio::join!(run_cleanup(&fixture, stopped, drain_limit), steer);
            })
            .await
            .unwrap();
            assert_eq!(fixture.claimed.load(Ordering::SeqCst), 1);
            assert_eq!(
                fixture.completed.load(Ordering::SeqCst),
                usize::from(permit_completion)
            );
            assert_eq!(fixture.failed.load(Ordering::SeqCst), 0);
        }
    }
}
