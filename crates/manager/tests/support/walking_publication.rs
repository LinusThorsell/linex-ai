//! Independent checkout validation and Git publication recovery.

use std::process::Command;

use linex_application::{
    ports::providers::{Operation, ReadyPublicationRequest, RefName},
    workflow::{
        jobs::{ClaimedTaskJob, JobCompletion, TaskJobKind, TaskJobRepository},
        outbox::AdmissionMode,
        publication::{PublicationError, PublicationRepository, publish_verified},
        transitions::{
            ObservationOutcome, PublicationChecks, TaskObservation, VerifiedExecutionFact,
            VerifiedTaskSignal, observe_verified_task,
        },
    },
};
use linex_domain::{
    CorrelationId, DomainEventId, ProviderEffectId, Revision, TaskId, workflow::ExecutionPhase,
};
use linex_persistence_postgres::PostgresPersistence;

use super::{
    Checkout, Fixture, MappedProject, ProviderFixture, StatusCode, VALIDATION_SCRIPT, claim_job,
    expire_job, restart_before_job, runtime_replica, send,
};

pub(super) async fn verify(
    f: &Fixture,
    provider: &ProviderFixture,
    task: TaskId,
    task_url: &str,
    mapped: &MappedProject,
    checkout: &Checkout,
) {
    let script = validation_script(f, task_url, mapped).await;
    let (manager, job) = restart_before_job(TaskJobKind::VerifyAndPublish, task).await;
    let input = manager
        .execution_input(job.lease.route.manager_context(), job.lease)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(input.phase, ExecutionPhase::Validating);
    let request = publication_request(provider, job, input.lineage, checkout);
    let failed_check = run_validation(checkout, &script, "unexpected contents");
    assert_eq!(failed_check, PublicationChecks::ValidationFailed);
    let blocked = publish_verified(
        &*manager,
        &provider.port,
        job.lease,
        request.clone(),
        input.lineage,
        failed_check,
    )
    .await;
    assert!(matches!(blocked, Err(PublicationError::Validation)));
    assert_eq!(provider.control.calls(Operation::GitPublish), 0);
    assert_eq!(provider.control.calls(Operation::GitPullRequestRead), 0);
    let checks = validate_candidate(checkout, &script, provider);
    assert_eq!(checks, PublicationChecks::Passed);
    assert!(
        manager
            .admit_publication(job.lease, DomainEventId::generate())
            .await
            .is_err()
    );

    provider.control.delay_next_publication();
    let pending = publish_verified(
        &*manager,
        &provider.port,
        job.lease,
        request.clone(),
        input.lineage,
        checks,
    )
    .await;
    assert!(matches!(pending, Err(PublicationError::Unconfirmed)));
    assert_eq!(provider.control.calls(Operation::GitPublish), 1);
    assert_validating(f, task_url).await;
    drop(manager);
    expire_job(job.lease).await;

    let restarted = runtime_replica();
    let recovered = claim_job(&restarted, TaskJobKind::VerifyAndPublish, task).await;
    assert_eq!(job.lease.route, recovered.lease.route);
    assert_eq!(job.lease.fence + 1, recovered.lease.fence);
    assert_eq!(
        restarted
            .admit_publication(job.lease, input.lineage)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        restarted
            .admit_publication(recovered.lease, input.lineage)
            .await
            .unwrap(),
        Some(AdmissionMode::Observe)
    );
    let pending = publish_verified(
        &*restarted,
        &provider.port,
        recovered.lease,
        request,
        input.lineage,
        checks,
    )
    .await;
    assert!(matches!(pending, Err(PublicationError::Unconfirmed)));
    assert_eq!(provider.control.calls(Operation::GitPublish), 1);
    assert_validating(f, task_url).await;
    provider.control.complete_delayed_publication();
    confirm_ready(&restarted, provider, recovered, checkout, &script).await;
    let next = send(
        &f.peer,
        "GET",
        &format!("{task_url}/details"),
        &f.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(next.status, StatusCode::OK);
    assert_eq!(next.body["task"]["lifecycle_state"], "awaiting_review");
    assert_eq!(next.body["executions"][0]["phase"], "succeeded");
    assert_eq!(next.body["merge_head"], checkout.head().as_str());
    assert_eq!(provider.control.calls(Operation::GitPublish), 1);
    assert_eq!(provider.control.calls(Operation::GitHead), 2);
}

async fn confirm_ready(
    manager: &PostgresPersistence,
    provider: &ProviderFixture,
    job: ClaimedTaskJob,
    checkout: &Checkout,
    script: &str,
) {
    let context = job.lease.route.manager_context();
    let current = manager
        .execution_input(context, job.lease)
        .await
        .unwrap()
        .unwrap();
    let request = publication_request(provider, job, current.lineage, checkout);
    let checks = validate_candidate(checkout, script, provider);
    provider
        .control
        .substitute_next_pr_head(provider.data.expected_head.clone());
    let mismatched = publish_verified(
        manager,
        &provider.port,
        job.lease,
        request.clone(),
        current.lineage,
        checks,
    )
    .await;
    assert!(matches!(mismatched, Err(PublicationError::Mismatch)));
    let fact = publish_verified(
        manager,
        &provider.port,
        job.lease,
        request,
        current.lineage,
        checks,
    )
    .await
    .unwrap();
    let outcome = manager
        .complete_execution(context, job.lease, current.binding, fact)
        .await
        .unwrap();
    assert_eq!(
        outcome,
        JobCompletion::Applied(Revision::new(job.issuing_revision.get() + 1).unwrap())
    );
    let late = observe_verified_task(
        manager,
        CorrelationId::generate(),
        TaskObservation {
            route: job.task,
            expected_revision: Revision::new(job.issuing_revision.get() + 1).unwrap(),
            signal: VerifiedTaskSignal::Execution {
                binding: current.binding,
                fact: VerifiedExecutionFact::AgentExitAndSnapshotSealed,
            },
        },
    )
    .await
    .unwrap();
    assert_eq!(late, ObservationOutcome::Stale);
}

fn publication_request(
    provider: &ProviderFixture,
    job: ClaimedTaskJob,
    lineage: DomainEventId,
    checkout: &Checkout,
) -> ReadyPublicationRequest {
    ReadyPublicationRequest {
        repository: provider.data.resource(2, "c"),
        branch: RefName::new(format!("linex/synthetic-{lineage}")).unwrap(),
        target: provider.data.git_default_ref.clone(),
        head: checkout.head(),
        effect_id: ProviderEffectId::from_uuid(job.lease.route.id.as_uuid()).unwrap(),
    }
}

async fn assert_validating(f: &Fixture, task_url: &str) {
    let status = send(
        &f.peer,
        "GET",
        &format!("{task_url}/details"),
        &f.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(status.status, StatusCode::OK);
    assert_eq!(status.body["task"]["lifecycle_state"], "validating");
    assert!(status.body["merge_head"].is_null());
}

async fn validation_script(f: &Fixture, task_url: &str, mapped: &MappedProject) -> String {
    let task = send(
        &f.peer,
        "GET",
        &format!("{task_url}/details"),
        &f.owner,
        None,
        &[],
    )
    .await;
    let settings = send(
        &f.app,
        "GET",
        &format!("{}/settings", mapped.path),
        &f.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(task.status, StatusCode::OK);
    assert_eq!(settings.status, StatusCode::OK);
    assert_eq!(
        settings.body["head"]["id"],
        task.body["settings_revision_id"]
    );
    let script = settings.body["head"]["effective"]["validation"]["body"]
        .as_str()
        .unwrap();
    assert_eq!(script, VALIDATION_SCRIPT);
    script.to_owned()
}

fn validate_candidate(
    checkout: &Checkout,
    script: &str,
    provider: &ProviderFixture,
) -> PublicationChecks {
    let base = provider.data.expected_head.as_str();
    assert!(checkout.is_clean());
    assert_eq!(checkout.git(&["rev-parse", "HEAD^1"]).trim(), base);
    assert!(checkout.git(&["diff", "--check", base, "HEAD"]).is_empty());
    assert_eq!(
        checkout.git(&["diff", "--name-only", base, "HEAD"]).trim(),
        "fixture.txt"
    );
    run_validation(checkout, script, "synthetic implementation")
}

fn run_validation(checkout: &Checkout, script: &str, expected: &str) -> PublicationChecks {
    let exit = Command::new("bash")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("EXPECTED_FIXTURE", expected)
        .current_dir(&checkout.0)
        .args(["-euo", "pipefail", "-c", script])
        .output()
        .unwrap()
        .status;
    if exit.success() {
        PublicationChecks::Passed
    } else {
        assert_eq!(exit.code(), Some(1));
        PublicationChecks::ValidationFailed
    }
}
