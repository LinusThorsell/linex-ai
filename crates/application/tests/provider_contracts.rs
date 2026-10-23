#[path = "../../../tests/contract/providers/mod.rs"]
mod contracts;

use contracts::{fake::FakeFactory, suites};

#[test]
fn all_five_ports_preserve_controlled_reset_time() {
    use contracts::{Fault, FixtureControl, FixtureFactory};
    use linex_application::ports::providers::*;
    suites::block_on(async {
        let contracts::Fixture {
            port,
            control,
            data,
        } = FakeFactory.fresh();
        let reset = "2026-11-01T12:34:56Z".parse().unwrap();
        control.set_time(reset);
        for op in [
            Operation::TicketRead,
            Operation::GitRead,
            Operation::ComputeAvailability,
            Operation::AgentObserve,
            Operation::ObjectRead,
        ] {
            control.fail_next(op, Fault::Reject(FailureKind::Throttled));
        }
        let resource = data.resource(0, "a");
        let errors = [
            port.read_work_item(data.context(0), &resource)
                .await
                .unwrap_err(),
            port.read_repository(data.context(0), &resource)
                .await
                .unwrap_err(),
            port.availability(data.platform, &data.selection)
                .await
                .unwrap_err(),
            AgentProvider::observe(
                &port,
                data.context(0),
                &data.invocation,
                &contracts::external("pending"),
            )
            .await
            .unwrap_err(),
            port.read(data.context(0), &data.scopes[0], ObjectKey([1; 32]))
                .await
                .unwrap_err(),
        ];
        for error in errors {
            assert_eq!(error.kind, FailureKind::Throttled);
            assert_eq!(error.metadata.rate.reset_at, Some(reset));
            assert_eq!(error.metadata.rate.retry_after_seconds, Some(17));
        }
    });
}

struct AlternateFactory;
impl contracts::FixtureFactory for AlternateFactory {
    type Port = contracts::fake::BehavioralProvider;
    type Control = contracts::fake::Control;
    fn fresh(&self) -> contracts::Fixture<Self::Port, Self::Control> {
        let mut data = contracts::FixtureData::synthetic();
        data.resource_ids = [
            contracts::external("101"),
            contracts::external("102"),
            contracts::external("103"),
        ];
        data.ticket_observed_version = None;
        data.git_requested_version = Some(contracts::version("synthetic-git-requested-v1"));
        data.git_observed_version = Some(contracts::version("synthetic-git-observed-v2"));
        data.expected_head =
            linex_application::ports::providers::CommitId::new("f".repeat(64)).unwrap();
        FakeFactory::with_data(data)
    }
}
struct NonIdempotentFactory;
impl contracts::FixtureFactory for NonIdempotentFactory {
    type Port = contracts::fake::BehavioralProvider;
    type Control = contracts::fake::Control;
    fn fresh(&self) -> contracts::Fixture<Self::Port, Self::Control> {
        let mut data = contracts::FixtureData::synthetic();
        data.deduplication =
            linex_application::ports::providers::EffectDeduplication::NotGuaranteed;
        FakeFactory::with_data(data)
    }
}
#[test]
fn non_idempotent_providers_do_not_promise_exactly_once_effects() {
    suites::run(suites::ticket(&NonIdempotentFactory));
    suites::run(suites::git(&NonIdempotentFactory));
    suites::run(suites::compute(&NonIdempotentFactory));
    suites::run(suites::agent(&NonIdempotentFactory));
    suites::run(suites::object(&NonIdempotentFactory));
}

#[test]
fn alternate_fixture_factory_runs_all_shared_contracts() {
    suites::run(suites::ticket(&AlternateFactory));
    suites::run(suites::git(&AlternateFactory));
    suites::run(suites::compute(&AlternateFactory));
    suites::run(suites::agent(&AlternateFactory));
    suites::run(suites::object(&AlternateFactory));
}

#[test]
fn ticket_provider_conformance() {
    suites::run(suites::ticket(&FakeFactory));
}
#[test]
fn git_provider_conformance() {
    suites::run(suites::git(&FakeFactory));
}
#[test]
fn compute_provider_conformance() {
    suites::run(suites::compute(&FakeFactory));
}
#[test]
fn agent_provider_conformance() {
    suites::run(suites::agent(&FakeFactory));
}
#[test]
fn object_store_conformance() {
    suites::run(suites::object(&FakeFactory));
}

#[test]
fn harness_detects_dropped_ticket_page() {
    assert_eq!(
        suites::block_on(suites::ticket(&contracts::adversarial::BrokenFactory)),
        Err(suites::ContractViolation(
            "pagination lost or invented rows"
        ))
    );
}
#[test]
fn harness_detects_git_connection_loss() {
    assert_eq!(
        suites::block_on(suites::git(&contracts::adversarial::BrokenFactory)),
        Err(suites::ContractViolation(
            "repository connection isolation lost"
        ))
    );
}
#[test]
fn harness_detects_false_compute_success() {
    assert_eq!(
        suites::block_on(suites::compute(&contracts::adversarial::BrokenFactory)),
        Err(suites::ContractViolation("failure was suppressed"))
    );
}
#[test]
fn harness_detects_agent_malformed_output_loss() {
    assert_eq!(
        suites::block_on(suites::agent(&contracts::adversarial::BrokenFactory)),
        Err(suites::ContractViolation(
            "agent outcome or diagnostic lost"
        ))
    );
}
#[test]
fn harness_detects_suppressed_object_denial() {
    assert_eq!(
        suites::block_on(suites::object(&contracts::adversarial::BrokenFactory)),
        Err(suites::ContractViolation("failure was suppressed"))
    );
}

#[test]
fn harness_detects_matching_incorrect_object_metadata() {
    assert_eq!(
        suites::block_on(suites::object(
            &contracts::adversarial::IncorrectObjectMetadataFactory {
                only_after_uncertain_put: false,
            }
        )),
        Err(suites::ContractViolation("object read metadata incorrect"))
    );
}

#[test]
fn harness_detects_incorrect_uncertain_put_metadata() {
    assert_eq!(
        suites::block_on(suites::object(
            &contracts::adversarial::IncorrectObjectMetadataFactory {
                only_after_uncertain_put: true,
            }
        )),
        Err(suites::ContractViolation("uncertain put cannot reconcile"))
    );
}
