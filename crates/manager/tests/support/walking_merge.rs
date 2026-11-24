//! Browser admission and leased reauthorization for an independently observed PR.

use linex_application::{
    ports::providers::{
        CommitId, FailureKind, GitReviewProvider, Operation, PullRequestApproval, TicketProvider,
    },
    workflow::{
        jobs::{ClaimedTaskJob, TaskJobKind, TaskJobRepository},
        merge_delivery::{MergeDeliveryRepository, deliver_merge},
        outbox::{
            AdmissionMode, DeliveryDisposition, EffectLease, EffectRecovery, EffectRoute,
            OutboxRepository, PlatformOutboxRepository, RecoveryAction, deliver_completion,
        },
        transitions::{
            MergeRequirements, ObservationOutcome, TaskMergeRepository, qualify_merge_check,
            recheck_merge_for_job,
        },
    },
};
use linex_domain::{
    AdministrativeReason, CorrelationId, DomainEventId, MergeMethod, TaskId,
    workflow::TaskLifecycle,
};
use linex_persistence_postgres::PostgresPersistence;
use sqlx::Connection as _;

use super::{
    Fixture, MappedProject, ProviderFixture, StatusCode, ViewerRole, claim_job,
    contracts::{Fault, FixtureControl, external},
    json, migration_connection, restart_before_job, runtime_replica, send,
};

pub(super) async fn qualify(
    fixture: &Fixture,
    provider: &ProviderFixture,
    task: TaskId,
    task_url: &str,
    mapped: &MappedProject,
    viewer: ViewerRole,
) {
    let browser = Browser { fixture, task_url };
    let review = browser.detail().await;
    let head = review.body["merge_head"].as_str().unwrap();
    let viewer_denied = browser.command(&fixture.other, &review, head).await;
    assert_eq!(viewer_denied.status, StatusCode::FORBIDDEN);
    let wrong_head = browser
        .command(&fixture.owner, &review, &"0".repeat(40))
        .await;
    assert_eq!(wrong_head.status, StatusCode::CONFLICT);
    assert_eq!(wrong_head.headers["etag"], review.headers["etag"]);
    assert!(
        runtime_replica()
            .due_jobs(TaskJobKind::VerifyMerge)
            .await
            .unwrap()
            .is_empty()
    );

    revoke_after_acceptance(&browser, provider, task, viewer).await;
    let operation = browser.accept(&fixture.owner).await;
    let (manager, job) = restart_before_job(TaskJobKind::VerifyMerge, task).await;
    let expected = CommitId::new(head).unwrap();
    for approval in [None, Some(provider.data.expected_head.clone())] {
        let result = check(&manager, provider, job, approval).await;
        assert_eq!(result, ObservationOutcome::Stale);
        assert_eq!(
            browser.detail().await.body["task"]["lifecycle_state"],
            "merge_queued"
        );
        assert_merge_effects(task, &[]).await;
    }
    let ObservationOutcome::Applied(state) = check(&manager, provider, job, Some(expected)).await
    else {
        panic!("the current approval and requirements should qualify the delayed merge");
    };
    assert_eq!(state.lifecycle, TaskLifecycle::Merging);
    browser.assert_operation(&operation, "applied").await;
    assert!(
        manager
            .due_jobs(TaskJobKind::VerifyMerge)
            .await
            .unwrap()
            .is_empty()
    );
    assert_merge_effects(task, &["pending"]).await;
    let settings = send(
        &fixture.app,
        "GET",
        &format!("{}/settings", mapped.path),
        &fixture.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(settings.status, StatusCode::OK);
    assert_eq!(
        settings.body["head"]["id"],
        review.body["settings_revision_id"]
    );
    let method: MergeMethod =
        serde_json::from_value(settings.body["head"]["effective"]["merge_method"].clone()).unwrap();
    assert_eq!(method, MergeMethod::Squash);
    deliver_and_confirm(&browser, provider, task, method).await;
    sync_completion(&browser, provider).await;
}

async fn revoke_after_acceptance(
    browser: &Browser<'_>,
    provider: &ProviderFixture,
    task: TaskId,
    mut role: ViewerRole,
) {
    browser.change_role(&mut role, "developer").await;
    browser.accept(&browser.fixture.other).await;
    let manager = runtime_replica();
    let job = claim_job(&manager, TaskJobKind::VerifyMerge, task).await;
    let input = manager
        .merge_job_input(job.lease.route.manager_context(), job.lease)
        .await
        .unwrap()
        .unwrap();
    browser.change_role(&mut role, "viewer").await;
    let ObservationOutcome::Applied(state) =
        check(&manager, provider, job, Some(input.pull_request.head)).await
    else {
        panic!("revoked merge authority must commit its audited disposition");
    };
    assert_eq!(state.lifecycle, TaskLifecycle::AwaitingReview);
    assert_merge_effects(task, &[]).await;
}

async fn deliver_and_confirm(
    browser: &Browser<'_>,
    provider: &ProviderFixture,
    task: TaskId,
    method: MergeMethod,
) {
    let original = runtime_replica();
    let effects = original.due_merge_effects().await.unwrap();
    let [route] = effects.as_slice() else {
        panic!("one due merge effect expected")
    };
    let route = *route;
    assert!(original.due_effects().await.unwrap().is_empty());
    assert!(
        original
            .claim_effect(route, DomainEventId::generate())
            .await
            .unwrap()
            .is_none()
    );
    let (stopped, mode) = take_merge(&original, route).await;
    assert_eq!(mode, AdmissionMode::Send);
    assert_eq!(provider.control.calls(Operation::GitMerge), 0);
    drop(original);
    effect_due_now(route).await;

    let sender = runtime_replica();
    let (lease, mode) = take_merge(&sender, route).await;
    assert_eq!(lease.fence, stopped.fence + 1);
    assert_eq!(mode, AdmissionMode::Send);
    assert!(sender.merge_effect_input(stopped).await.unwrap().is_none());
    check_requirements_again_before_send(browser, provider, &sender, lease, method).await;
    drop(sender);
    effect_due_now(route).await;

    let sender = runtime_replica();
    let (lease, mode) = take_merge(&sender, route).await;
    assert_eq!(mode, AdmissionMode::Send);
    let resource = provider.data.resource(2, "c");
    provider
        .control
        .fail_next(Operation::GitMerge, Fault::LoseResponse);
    provider
        .control
        .fail_next(Operation::GitMergeRead, Fault::Reject(FailureKind::Missing));
    assert!(
        deliver_merge(&*sender, &provider.port, lease, mode, &resource, method)
            .await
            .unwrap()
    );
    assert_eq!(provider.control.calls(Operation::GitMerge), 1);
    assert_eq!(
        browser.detail().await.body["task"]["lifecycle_state"],
        "merging"
    );
    assert_merge_effects(task, &["uncertain"]).await;
    assert!(sender.due_effects().await.unwrap().is_empty());
    drop(sender);
    effect_due_now(route).await;

    let observer = runtime_replica();
    let (lease, mode) = take_merge(&observer, route).await;
    assert_eq!(mode, AdmissionMode::Observe);
    let mut inject = migration_connection().await;
    sqlx::raw_sql(
        "ALTER TABLE linex.provider_effects ADD CONSTRAINT fixture_reject_completion
                  CHECK (kind<>'plane_completed') NOT VALID",
    )
    .execute(&mut inject)
    .await
    .unwrap();
    let blocked = deliver_merge(&*observer, &provider.port, lease, mode, &resource, method).await;
    sqlx::raw_sql("ALTER TABLE linex.provider_effects DROP CONSTRAINT fixture_reject_completion")
        .execute(&mut inject)
        .await
        .unwrap();
    assert!(blocked.is_err());
    assert_eq!(
        browser.detail().await.body["task"]["lifecycle_state"],
        "merging"
    );
    assert_merge_effects(task, &["uncertain"]).await;
    assert!(observer.due_effects().await.unwrap().is_empty());
    assert!(
        deliver_merge(&*observer, &provider.port, lease, mode, &resource, method)
            .await
            .unwrap()
    );
    assert_committed_completion(task, route).await;
    assert_eq!(provider.control.calls(Operation::GitMerge), 1);
    assert_eq!(provider.control.calls(Operation::GitMergeRead), 3);
    browser.assert_viewer_sync("sync_pending", "pending").await;
}

async fn check_requirements_again_before_send(
    browser: &Browser<'_>,
    provider: &ProviderFixture,
    manager: &PostgresPersistence,
    lease: EffectLease,
    method: MergeMethod,
) {
    let input = manager.merge_effect_input(lease).await.unwrap().unwrap();
    let repo = provider.data.resource(2, "c");
    let approval = PullRequestApproval {
        reviewer: external("synthetic-repository-reviewer"),
        head: input.pull_request.head,
        eligible_human: true,
    };
    let number = input.pull_request.number;
    provider
        .control
        .set_merge_requirements(&repo, number, Some(approval.clone()), true, false);
    assert!(
        deliver_merge(
            manager,
            &provider.port,
            lease,
            AdmissionMode::Send,
            &repo,
            method
        )
        .await
        .unwrap()
    );
    assert_eq!(provider.control.calls(Operation::GitMerge), 0);
    assert_eq!(
        browser.detail().await.body["task"]["lifecycle_state"],
        "merging"
    );
    provider
        .control
        .set_merge_requirements(&repo, number, Some(approval), true, true);
}

async fn take_merge(
    manager: &PostgresPersistence,
    route: EffectRoute,
) -> (EffectLease, AdmissionMode) {
    manager
        .claim_merge_effect(route, DomainEventId::generate())
        .await
        .unwrap()
        .unwrap()
}

async fn sync_completion(browser: &Browser<'_>, provider: &ProviderFixture) {
    let stopped = runtime_replica();
    let routes = stopped.due_effects().await.unwrap();
    let [route] = routes.as_slice() else {
        panic!("one due Plane completion intent expected")
    };
    let route = *route;
    let (claimed, mode) = take_completion(&stopped, route).await;
    assert_eq!(mode, AdmissionMode::Send);
    assert_eq!(provider.control.calls(Operation::TicketComment), 0);
    drop(stopped);
    effect_due_now(route).await;
    let rejected = reject_and_recover_completion(browser, provider, route).await;
    assert_eq!(rejected.fence, claimed.fence + 1);

    let sender = runtime_replica();
    let (lease, mode) = take_completion(&sender, route).await;
    assert_eq!(lease.fence, rejected.fence + 2);
    assert_eq!(mode, AdmissionMode::Send);
    provider.control.fail_next(
        Operation::TicketComment,
        Fault::Reject(FailureKind::Transient),
    );
    assert!(
        deliver_completion(&*sender, &provider.port, lease, mode)
            .await
            .unwrap()
    );
    browser.assert_viewer_sync("sync_pending", "pending").await;
    assert_eq!(provider.control.calls(Operation::TicketComment), 2);
    assert!(
        provider
            .control
            .ticket_comment_body(&provider.data.resource(0, "a"), route.id)
            .is_none()
    );
    drop(sender);
    effect_due_now(route).await;

    let sender = runtime_replica();
    let (lease, mode) = take_completion(&sender, route).await;
    assert_eq!(mode, AdmissionMode::Send);
    provider
        .control
        .fail_next(Operation::TicketComment, Fault::LoseResponse);
    assert!(
        deliver_completion(&*sender, &provider.port, lease, mode)
            .await
            .unwrap()
    );
    browser
        .assert_viewer_sync("sync_pending", "uncertain")
        .await;
    drop(sender);
    effect_due_now(route).await;

    let observer = runtime_replica();
    let (lease, mode) = take_completion(&observer, route).await;
    assert_eq!(mode, AdmissionMode::Observe);
    assert!(
        deliver_completion(&*observer, &provider.port, lease, mode)
            .await
            .unwrap()
    );
    assert_eq!(provider.control.calls(Operation::TicketComment), 3);
    let work_item = provider.data.resource(0, "a");
    let receipt = provider
        .port
        .observe_comment(route.manager_context(), &work_item, route.id)
        .await
        .unwrap()
        .value;
    assert_eq!(receipt.effect_id, route.id);
    let body = provider
        .control
        .ticket_comment_body(&work_item, route.id)
        .unwrap();
    assert_eq!(
        body.as_str(),
        format!(
            "Linex verified that this task was completed.\n\n<!-- linex-effect:{} -->",
            route.id
        )
    );
    browser
        .assert_viewer_sync("synchronized", "succeeded")
        .await;
}

async fn reject_and_recover_completion(
    browser: &Browser<'_>,
    provider: &ProviderFixture,
    route: EffectRoute,
) -> EffectLease {
    let manager = runtime_replica();
    let (lease, mode) = take_completion(&manager, route).await;
    assert_eq!(mode, AdmissionMode::Send);
    provider
        .control
        .fail_next(Operation::TicketComment, Fault::Reject(FailureKind::Denied));
    assert!(
        deliver_completion(&*manager, &provider.port, lease, mode)
            .await
            .unwrap()
    );
    browser
        .assert_viewer_sync("sync_failed", "dead_letter")
        .await;
    assert_eq!(provider.control.calls(Operation::TicketComment), 1);
    let detail = browser.detail().await;
    let project = detail.body["task"]["project_id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        manager
            .recover_effect(
                browser.fixture.scoped_admin,
                EffectRecovery {
                    route,
                    project,
                    expected_fence: lease.fence,
                    action: RecoveryAction::Retry,
                    reason: AdministrativeReason::new("Synthetic provider permission restored")
                        .unwrap(),
                }
            )
            .await
            .unwrap(),
        DeliveryDisposition::Pending
    );
    effect_due_now(route).await;
    lease
}

async fn take_completion(
    manager: &PostgresPersistence,
    route: EffectRoute,
) -> (EffectLease, AdmissionMode) {
    manager
        .claim_effect(route, DomainEventId::generate())
        .await
        .unwrap()
        .unwrap()
}

async fn effect_due_now(route: EffectRoute) {
    let mut connection = migration_connection().await;
    let mut tx = connection.begin().await.unwrap();
    sqlx::raw_sql(
        "ALTER TABLE linex.provider_effects DISABLE ROW LEVEL SECURITY;
                  ALTER TABLE linex.provider_effect_dispatch DISABLE ROW LEVEL SECURITY",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    let due: time::OffsetDateTime = sqlx::query_scalar(
        "UPDATE linex.provider_effects SET available_at=transaction_timestamp()-interval '1 second',
         lease_until=CASE WHEN lease_owner IS NOT NULL THEN transaction_timestamp()-interval '1 second' END
         WHERE organization_id=$1 AND id=$2 AND disposition IN ('pending','uncertain')
         RETURNING COALESCE(lease_until,available_at)",
    ).bind(route.organization.as_uuid()).bind(route.id.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    assert_eq!(sqlx::query("UPDATE linex.provider_effect_dispatch SET due_at=$3 WHERE organization_id=$1 AND effect_id=$2")
        .bind(route.organization.as_uuid()).bind(route.id.as_uuid()).bind(due).execute(&mut *tx).await.unwrap().rows_affected(), 1);
    sqlx::raw_sql(
        "ALTER TABLE linex.provider_effects ENABLE ROW LEVEL SECURITY;
                  ALTER TABLE linex.provider_effect_dispatch ENABLE ROW LEVEL SECURITY",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

async fn assert_committed_completion(task: TaskId, route: EffectRoute) {
    let mut connection = migration_connection().await;
    let mut tx = connection.begin().await.unwrap();
    sqlx::raw_sql(
        "ALTER TABLE linex.tasks DISABLE ROW LEVEL SECURITY;
                  ALTER TABLE linex.task_events DISABLE ROW LEVEL SECURITY;
                  ALTER TABLE linex.provider_effects DISABLE ROW LEVEL SECURITY",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    let committed: (String, String, String, String, bool) = sqlx::query_as(
        "SELECT t.lifecycle_state, event.reason_code, merge.disposition, plane.disposition,
                merge.action_id IS NOT NULL
         FROM linex.tasks t
         JOIN linex.task_events event ON (event.organization_id,event.project_id,event.task_id,event.revision)
           =(t.organization_id,t.project_id,t.id,t.revision)
         JOIN linex.provider_effects merge ON (merge.organization_id,merge.project_id,merge.task_id)
           =(t.organization_id,t.project_id,t.id) AND merge.id=$3
         JOIN linex.provider_effects plane ON (plane.organization_id,plane.project_id,plane.task_id,plane.task_revision)
           =(t.organization_id,t.project_id,t.id,t.revision) AND plane.kind='plane_completed'
         WHERE t.organization_id=$1 AND t.id=$2",
    ).bind(route.organization.as_uuid()).bind(task.as_uuid()).bind(route.id.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(
        committed,
        (
            "completed".into(),
            "merged".into(),
            "succeeded".into(),
            "pending".into(),
            true
        )
    );
}

async fn check(
    manager: &PostgresPersistence,
    provider: &ProviderFixture,
    job: ClaimedTaskJob,
    approval: Option<CommitId>,
) -> ObservationOutcome {
    let context = job.lease.route.manager_context();
    let input = manager
        .merge_job_input(context, job.lease)
        .await
        .unwrap()
        .unwrap();
    let resource = provider.data.resource(2, "c");
    let number = input.pull_request.number;
    let eligible = approval.as_ref() == Some(&input.pull_request.head);
    provider.control.set_merge_requirements(
        &resource,
        number,
        approval.map(|head| PullRequestApproval {
            reviewer: external("synthetic-repository-reviewer"),
            head,
            eligible_human: true,
        }),
        true,
        true,
    );
    let observed = provider
        .port
        .observe_merge_requirements(context, &resource, number)
        .await
        .unwrap()
        .value;
    let qualified = qualify_merge_check(input, &resource, observed).unwrap();
    assert_eq!(
        qualified.requirements,
        if eligible {
            MergeRequirements::Satisfied
        } else {
            MergeRequirements::Pending
        }
    );
    recheck_merge_for_job(manager, CorrelationId::generate(), qualified, job.lease)
        .await
        .unwrap()
}

struct Browser<'a> {
    fixture: &'a Fixture,
    task_url: &'a str,
}

impl Browser<'_> {
    async fn assert_viewer_sync(&self, status: &str, disposition: &str) {
        let task = send(
            &self.fixture.peer,
            "GET",
            self.task_url,
            &self.fixture.other,
            None,
            &[],
        )
        .await;
        assert_eq!(task.status, StatusCode::OK);
        assert_eq!(task.body["lifecycle_state"], "completed");
        assert_eq!(task.body["plane_sync"]["status"], status);
        assert_eq!(task.body["plane_sync"]["disposition"], disposition);
        let sync = task.body["plane_sync"].as_object().unwrap();
        assert!(
            sync.keys()
                .all(|key| matches!(key.as_str(), "status" | "disposition" | "diagnostic_code"))
        );
    }

    async fn detail(&self) -> super::super::Reply {
        let reply = send(
            &self.fixture.peer,
            "GET",
            &format!("{}/details", self.task_url),
            &self.fixture.owner,
            None,
            &[],
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK);
        reply
    }

    async fn command(
        &self,
        actor: &str,
        review: &super::super::Reply,
        head: &str,
    ) -> super::super::Reply {
        send(
            &self.fixture.app,
            "POST",
            &format!("{}/commands/merge", self.task_url),
            actor,
            Some(json!({"expected_state":"awaiting_review", "expected_head":head})),
            &[
                ("If-Match", review.headers["etag"].to_str().unwrap()),
                ("Idempotency-Key", "walking-skeleton-merge"),
            ],
        )
        .await
    }

    async fn accept(&self, actor: &str) -> String {
        let review = self.detail().await;
        let accepted = self
            .command(actor, &review, review.body["merge_head"].as_str().unwrap())
            .await;
        assert_eq!(accepted.status, StatusCode::ACCEPTED);
        assert_eq!(
            accepted.body["accepted_revision"],
            review.body["task"]["revision"].as_i64().unwrap() + 1
        );
        let url = accepted.body["operation_url"].as_str().unwrap();
        assert_eq!(accepted.headers["location"], url);
        let operation = self.assert_operation(url, "accepted").await;
        assert_eq!(operation["id"], accepted.body["operation_id"]);
        url.to_owned()
    }

    async fn assert_operation(&self, url: &str, state: &str) -> serde_json::Value {
        let operation = send(
            &self.fixture.peer,
            "GET",
            url,
            &self.fixture.owner,
            None,
            &[],
        )
        .await;
        assert_eq!(operation.status, StatusCode::OK);
        assert_eq!(operation.body["kind"], "merge");
        assert_eq!(operation.body["task_url"], self.task_url);
        assert_eq!(operation.body["state"], state);
        operation.body
    }

    async fn change_role(&self, role: &mut ViewerRole, next: &str) {
        let revision = send(
            &self.fixture.app,
            "PATCH",
            &role.path,
            &self.fixture.owner,
            Some(json!({"role":next})),
            &[("If-Match", &role.etag)],
        )
        .await;
        assert_eq!(revision.status, StatusCode::OK);
        revision.headers["etag"]
            .to_str()
            .unwrap()
            .clone_into(&mut role.etag);
    }
}

async fn assert_merge_effects(task: TaskId, expected: &[&str]) {
    let mut connection = migration_connection().await;
    let mut tx = connection.begin().await.unwrap();
    sqlx::raw_sql("ALTER TABLE linex.provider_effects DISABLE ROW LEVEL SECURITY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let effects: Vec<String> = sqlx::query_scalar(
        "SELECT disposition FROM linex.provider_effects WHERE task_id=$1 AND kind='merge_pull_request' ORDER BY task_revision",
    ).bind(task.as_uuid()).fetch_all(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(effects, expected);
}
