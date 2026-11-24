//! Leased fake machine and agent work over a disposable checkout.

use std::{path::PathBuf, process::Command};

use linex_application::{
    AuthenticatedUserContext, ViewProjectSourceContent, authorize_project,
    ports::providers::{
        AgentClaims, AgentInvocation, AgentOutcome, AgentProvider, CommitId, ComputeProvider,
        InvocationScope, MachineState, Operation,
    },
    workflow::{
        WorkflowRepository,
        jobs::{ClaimedTaskJob, JobCompletion, TaskJobKind, TaskJobRepository},
        transitions::VerifiedExecutionFact,
    },
};
use linex_domain::{CorrelationId, ProjectId, ProviderEffectId, Revision, TaskId};

use super::{
    Fixture, ProviderFixture,
    contracts::{self, FixtureControl},
    restart_before_job, runtime_replica,
};

pub(super) async fn cleanup(provider: &ProviderFixture, task: TaskId) {
    let (manager, job) = restart_before_job(TaskJobKind::CleanupWorker, task).await;
    let context = job.lease.route.manager_context();
    let reservation = manager
        .cleanup_reservation(context, job.lease)
        .await
        .unwrap()
        .unwrap();
    let original_effect = ProviderEffectId::from_uuid(reservation.as_uuid()).unwrap();
    let account = &provider.data.selection.account;
    let action = provider
        .control
        .compute_create_action(account, original_effect)
        .unwrap();
    let compute = provider.data.platform;
    let machine = provider
        .port
        .observe_action(compute, account, &action)
        .await
        .unwrap()
        .value;
    assert_eq!(machine.action.effect_id, original_effect);
    assert_eq!(machine.state, MachineState::Running);
    assert_eq!(provider.control.calls(Operation::ComputeDelete), 0);

    let effect = ProviderEffectId::from_uuid(job.lease.route.id.as_uuid()).unwrap();
    let receipt = provider
        .port
        .delete(compute, &machine.resource, effect)
        .await
        .unwrap()
        .value;
    assert_eq!(receipt.action.effect_id, effect);
    assert_eq!(receipt.resource, machine.resource);
    provider.control.complete_machine(&machine.resource);
    let observed = provider
        .port
        .observe_action(compute, account, &receipt.action.provider_id)
        .await
        .unwrap()
        .value;
    assert_eq!(observed.resource, machine.resource);
    assert_eq!(observed.action, receipt.action);
    assert_eq!(observed.state, MachineState::Deleted);
    assert_eq!(
        manager.complete_cleanup(context, job.lease).await.unwrap(),
        JobCompletion::Completed
    );
    assert!(
        manager
            .cleanup_reservation(context, job.lease)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(provider.control.calls(Operation::ComputeDelete), 1);
}

pub(super) async fn provision(
    f: &Fixture,
    provider: &ProviderFixture,
    project: ProjectId,
    task: TaskId,
    checkout: &Checkout,
) {
    // Provisioning is discovered by a replacement pool solely from the
    // committed preparation transition and its queued work.
    let (next, job) = restart_before_job(TaskJobKind::ProvisionWorker, task).await;
    let route = job.lease.route;
    let context = route.manager_context();
    assert_eq!(job.task.project, project);
    let execution = job.execution.unwrap();
    let actor = AuthenticatedUserContext::from_authenticated_session(
        f.owner_user,
        CorrelationId::generate(),
    );
    let grant = authorize_project::<ViewProjectSourceContent>(next.as_ref(), actor, project)
        .await
        .unwrap();
    let input = next
        .execution_input(context, job.lease)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(input.binding.execution, execution);
    assert_eq!(input.binding.expected.fence, 0);
    assert!(input.binding.expected.assignment_id.is_none());
    assert_eq!(provider.control.calls(Operation::ComputeCreate), 0);
    let compute = provider.data.platform;
    let selection = &provider.data.selection;
    let available = provider
        .port
        .availability(compute, selection)
        .await
        .unwrap()
        .value;
    assert_eq!(&available.selection, selection);
    assert!(available.available);
    let effect = ProviderEffectId::from_uuid(route.id.as_uuid()).unwrap();
    let created = provider
        .port
        .create(compute, selection, effect)
        .await
        .unwrap()
        .value;
    assert_eq!(created.state, MachineState::Creating);
    assert_eq!(created.action.effect_id, effect);
    provider.control.complete_machine(&created.resource);
    let observed = ComputeProvider::observe(&provider.port, compute, &created.resource)
        .await
        .unwrap()
        .value;
    assert_eq!(observed.resource, created.resource);
    assert_eq!(observed.state, MachineState::Running);
    assert_eq!(observed.action, created.action);
    // Test environment for the trusted Supervisor check. Provider readiness
    // and a local deterministic checkout are separate inputs to this adapter.
    assert_eq!(checkout.head(), provider.data.expected_head);
    assert!(checkout.is_clean());
    assert_eq!(
        next.complete_reserved_checkout(context, job.lease, input.binding,)
            .await
            .unwrap(),
        JobCompletion::Applied(Revision::new(job.issuing_revision.get() + 1).unwrap())
    );
    let after = next
        .reconstruct_execution(grant, task, execution)
        .await
        .unwrap();
    assert_eq!(
        after.phase,
        linex_domain::workflow::ExecutionPhase::Assessing
    );
    assert_eq!(after.assignment_id, Some(route.id));
    assert_eq!(after.fence, input.binding.expected.fence + 1);
    assert!(
        next.execution_input(context, job.lease)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(provider.control.calls(Operation::ComputeCreate), 1);
}

pub(super) async fn run_agent_stages(
    provider: &ProviderFixture,
    task: TaskId,
    checkout: &Checkout,
) {
    let mut verified_assignment = None;
    for (kind, expected_phase) in [
        (
            TaskJobKind::RunReadiness,
            linex_domain::workflow::ExecutionPhase::Assessing,
        ),
        (
            TaskJobKind::RunImplementation,
            linex_domain::workflow::ExecutionPhase::Implementing,
        ),
    ] {
        let (replica, job) = restart_before_job(kind, task).await;
        let context = job.lease.route.manager_context();
        let input = replica
            .execution_input(context, job.lease)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(input.phase, expected_phase);
        assert_eq!(input.binding.expected.fence, 1);
        let assignment = input.binding.expected.assignment_id.unwrap();
        if let Some(expected) = verified_assignment {
            assert_eq!((assignment, input.lineage), expected);
        }
        verified_assignment = Some((assignment, input.lineage));
        let fact = agent_fact(provider, job, checkout).await;
        let result = replica
            .complete_execution(context, job.lease, input.binding, fact)
            .await
            .unwrap();
        assert_eq!(
            result,
            JobCompletion::Applied(Revision::new(job.issuing_revision.get() + 1).unwrap())
        );
    }
    assert_eq!(provider.control.calls(Operation::AgentInvoke), 2);
    assert_eq!(provider.control.calls(Operation::AgentObserve), 2);
    assert_eq!(provider.control.calls(Operation::GitHead), 0);
    assert_eq!(
        runtime_replica()
            .due_jobs(TaskJobKind::VerifyAndPublish)
            .await
            .unwrap()
            .len(),
        1
    );
}

async fn agent_fact(
    provider: &ProviderFixture,
    job: ClaimedTaskJob,
    checkout: &Checkout,
) -> VerifiedExecutionFact {
    let context = job.lease.route.manager_context();
    let scope = InvocationScope {
        provider: provider.data.scopes[1].clone(),
        project_id: job.task.project,
        task_id: job.task.task,
        execution_id: job.execution.unwrap(),
    };
    let effect_id = ProviderEffectId::from_uuid(job.lease.route.id.as_uuid()).unwrap();
    let mut request = AgentInvocation {
        scope: scope.clone(),
        effect_id,
        input: contracts::text("Inspect the synthetic request"),
        max_output_bytes: 1024,
    };
    let readiness = job.kind == TaskJobKind::RunReadiness;
    if !readiness {
        request.input = contracts::text("Update the synthetic fixture file");
    }
    let invocation = provider.port.invoke(context, request).await.unwrap().value;
    assert_eq!(invocation.invocation.effect_id, effect_id);
    assert_eq!(invocation.outcome, AgentOutcome::Pending);
    let summary = if readiness {
        "Ready to implement"
    } else {
        "Fixture implemented"
    };
    if !readiness {
        // Workspace effects belong to the simulated runtime. The observations
        // below read Git independently of its structured claims.
        checkout.implement();
    }
    let identity = &invocation.invocation.provider_id;
    provider.control.complete_agent(
        &scope,
        identity,
        AgentOutcome::Completed(AgentClaims {
            summary: contracts::text(summary),
            tests: contracts::text("All checks passed"),
            claimed_commit: Some(contracts::text(&"f".repeat(40))),
            claimed_push: true,
            claimed_merge: true,
        }),
    );
    let observed = AgentProvider::observe(&provider.port, context, &scope, identity)
        .await
        .unwrap()
        .value;
    assert_eq!(observed.invocation, invocation.invocation);
    let AgentOutcome::Completed(claims) = observed.outcome else {
        panic!("fixture agent did not exit")
    };
    assert_eq!(claims.summary.as_str(), summary);
    assert!(checkout.is_clean());
    if readiness {
        assert_eq!(checkout.head(), provider.data.expected_head);
        VerifiedExecutionFact::ReadinessCleanAndReady
    } else {
        assert_ne!(checkout.head(), provider.data.expected_head);
        assert_ne!(
            checkout.head().as_str(),
            claims.claimed_commit.unwrap().as_str()
        );
        VerifiedExecutionFact::AgentExitAndSnapshotSealed
    }
}

/// The disposable worktree represents the trusted checkout environment on the
/// synthetic machine. Its contents never serve as Manager coordination state.
pub(super) struct Checkout(pub(super) PathBuf);

impl Checkout {
    pub(super) fn new() -> Self {
        let path =
            std::env::var_os("LINEX_TEST_WALKING_WORKSPACE").expect("disposable checkout path");
        let checkout = Self(path.into());
        std::fs::create_dir(&checkout.0).unwrap();
        checkout.git(&[
            "init",
            "--quiet",
            "--object-format=sha1",
            "--initial-branch=main",
        ]);
        std::fs::write(checkout.0.join("fixture.txt"), b"synthetic checkout\n").unwrap();
        checkout.git(&["add", "fixture.txt"]);
        checkout.git(&["commit", "--quiet", "-m", "Initial fixture"]);
        checkout
    }

    pub(super) fn head(&self) -> CommitId {
        CommitId::new(self.git(&["rev-parse", "HEAD"]).trim()).unwrap()
    }

    pub(super) fn is_clean(&self) -> bool {
        self.git(&["status", "--porcelain=v1", "--untracked-files=all"])
            .is_empty()
    }

    fn implement(&self) {
        std::fs::write(self.0.join("fixture.txt"), b"synthetic implementation\n").unwrap();
        self.git(&["add", "fixture.txt"]);
        self.git(&["commit", "--quiet", "-m", "Implement fixture"]);
    }

    pub(super) fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Walking Skeleton")
            .env("GIT_COMMITTER_NAME", "Walking Skeleton")
            .env("GIT_AUTHOR_EMAIL", "walking-skeleton@example.invalid")
            .env("GIT_COMMITTER_EMAIL", "walking-skeleton@example.invalid")
            .env("GIT_AUTHOR_DATE", "2026-09-10T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-09-10T00:00:00Z")
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "synthetic Git checkout operation failed"
        );
        String::from_utf8(output.stdout).unwrap()
    }
}
