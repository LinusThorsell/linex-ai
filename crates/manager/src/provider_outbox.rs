//! Bounded delivery and reconciliation loops for the transactional outbox.

use std::{sync::Arc, time::Duration};

use linex_application::{
    ports::providers::TicketProvider,
    workflow::{
        WorkflowFailure,
        outbox::{
            AdmissionMode, DeliveryCode, DeliveryResult, OutboxRepository, deliver_completion,
        },
        reconciliation::ReconciliationRepository,
    },
};
use linex_domain::DomainEventId;
use linex_persistence_postgres::PostgresPersistence;
use tokio::{sync::watch, time};

const POLL: Duration = Duration::from_secs(2);
const OPERATION_LIMIT: Duration = Duration::from_secs(5);

pub(super) async fn run(repository: Arc<PostgresPersistence>, stop: watch::Receiver<bool>) {
    // The live Plane adapter has no comment send or observation contract.
    // Pending effects remain operationally visible without acquiring credentials.
    tokio::join!(
        deliver(repository.as_ref(), None, stop.clone()),
        reconcile(repository.as_ref(), stop)
    );
}

async fn deliver(
    repository: &impl OutboxRepository,
    provider: Option<&dyn TicketProvider>,
    mut stop: watch::Receiver<bool>,
) {
    let owner = DomainEventId::generate();
    let mut interval = poll_interval();
    while tick(&mut interval, &mut stop).await {
        let routes = tokio::select! {
            biased;
            _ = stop.changed() => return,
            result = repository.due_effects() => match result {
                Ok(routes) => routes,
                Err(error) => { log_failure(error); continue; }
            }
        };
        for route in routes {
            if stopping(&stop) {
                return;
            }
            let claim = tokio::select! {
                biased;
                _ = stop.changed() => return,
                result = repository.claim_effect(route, owner) => match result {
                    Ok(Some(claim)) => claim,
                    Ok(None) => continue,
                    Err(error) => { log_failure(error); continue; }
                }
            };
            let (lease, mode) = claim;
            let work = async {
                if stopping(&stop) {
                    if mode == AdmissionMode::Send {
                        return repository
                            .finish_effect(lease, DeliveryResult::Blocked(DeliveryCode::Released))
                            .await;
                    }
                    return Ok(false);
                }
                if let Some(port) = provider {
                    deliver_completion(repository, port, lease, mode).await
                } else {
                    repository
                        .finish_effect(lease, DeliveryResult::Blocked(DeliveryCode::Unsupported))
                        .await
                }
            };
            report(&time::timeout(OPERATION_LIMIT, work).await);
        }
    }
}

async fn reconcile(repository: &impl ReconciliationRepository, mut stop: watch::Receiver<bool>) {
    let owner = DomainEventId::generate();
    let mut interval = poll_interval();
    while tick(&mut interval, &mut stop).await {
        let routes = tokio::select! {
            biased;
            _ = stop.changed() => return,
            result = repository.due_checkpoints() => match result {
                Ok(routes) => routes,
                Err(error) => { log_failure(error); continue; }
            }
        };
        for route in routes {
            if stopping(&stop) {
                return;
            }
            let lease = tokio::select! {
                biased;
                _ = stop.changed() => return,
                result = repository.claim_checkpoint(route, owner) => match result {
                    Ok(Some(lease)) => lease,
                    Ok(None) => continue,
                    Err(error) => { log_failure(error); continue; }
                }
            };
            if stopping(&stop) {
                return;
            }
            report(&time::timeout(OPERATION_LIMIT, repository.reconcile_page(lease)).await);
        }
    }
}

fn poll_interval() -> time::Interval {
    let mut interval = time::interval(POLL);
    interval.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    interval
}

async fn tick(interval: &mut time::Interval, stop: &mut watch::Receiver<bool>) -> bool {
    if stopping(stop) {
        return false;
    }
    tokio::select! {
        biased;
        _ = stop.changed() => false,
        _ = interval.tick() => true,
    }
}

fn stopping(stop: &watch::Receiver<bool>) -> bool {
    *stop.borrow() || stop.has_changed().is_err()
}

fn report(result: &Result<Result<bool, WorkflowFailure>, time::error::Elapsed>) {
    match result {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => log_failure(*error),
        Err(_) => tracing::debug!(target: "linex_manager", "provider_outbox_operation_timeout"),
    }
}

fn log_failure(error: WorkflowFailure) {
    tracing::debug!(target: "linex_manager", category = ?error, "provider_outbox_operation_failed");
}

#[cfg(test)]
mod tests {
    use super::*;
    use linex_application::{
        BoxFuture,
        ports::providers::ExternalId,
        workflow::outbox::{Admission, EffectLease, EffectRoute},
    };
    use linex_domain::{OrganizationId, ProviderEffectId};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct StoppingRepository {
        stop: watch::Sender<bool>,
        mode: AdmissionMode,
        organization: OrganizationId,
        claims: AtomicUsize,
        released: AtomicUsize,
    }

    impl OutboxRepository for StoppingRepository {
        fn due_effects(&self) -> BoxFuture<'_, Result<Vec<EffectRoute>, WorkflowFailure>> {
            Box::pin(async {
                Ok((0..2)
                    .map(|_| EffectRoute {
                        organization: self.organization,
                        id: ProviderEffectId::generate(),
                    })
                    .collect())
            })
        }

        fn claim_effect(
            &self,
            route: EffectRoute,
            owner: DomainEventId,
        ) -> BoxFuture<'_, Result<Option<(EffectLease, AdmissionMode)>, WorkflowFailure>> {
            Box::pin(async move {
                self.claims.fetch_add(1, Ordering::SeqCst);
                self.stop.send(true).unwrap();
                Ok(Some((
                    EffectLease {
                        route,
                        owner,
                        fence: 1,
                    },
                    self.mode,
                )))
            })
        }

        fn admit_effect(
            &self,
            _: EffectLease,
            _: AdmissionMode,
        ) -> BoxFuture<'_, Result<Admission, WorkflowFailure>> {
            panic!("a stopped dispatcher has no provider admission")
        }

        fn record_comment_receipt(
            &self,
            _: EffectLease,
            _: ExternalId,
        ) -> BoxFuture<'_, Result<bool, WorkflowFailure>> {
            panic!("a stopped dispatcher has no provider receipt")
        }

        fn finish_effect(
            &self,
            _: EffectLease,
            result: DeliveryResult,
        ) -> BoxFuture<'_, Result<bool, WorkflowFailure>> {
            Box::pin(async move {
                assert_eq!(result, DeliveryResult::Blocked(DeliveryCode::Released));
                self.released.fetch_add(1, Ordering::SeqCst);
                Ok(true)
            })
        }
    }

    #[tokio::test]
    async fn shutdown_returns_only_unstarted_sends_and_stops_claim_intake() {
        for mode in [AdmissionMode::Send, AdmissionMode::Observe] {
            let (stop, receiver) = watch::channel(false);
            let repository = StoppingRepository {
                stop,
                mode,
                organization: OrganizationId::generate(),
                claims: AtomicUsize::new(0),
                released: AtomicUsize::new(0),
            };
            time::timeout(Duration::from_secs(2), deliver(&repository, None, receiver))
                .await
                .unwrap();
            assert_eq!(repository.claims.load(Ordering::SeqCst), 1);
            assert_eq!(
                repository.released.load(Ordering::SeqCst),
                usize::from(mode == AdmissionMode::Send)
            );
        }
    }
}
