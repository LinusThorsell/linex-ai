//! Browser admission and leased reauthorization for an independently observed PR.

use linex_application::{
    AuthenticatedUserContext, RequestMerge, authorize_project,
    ports::providers::{
        CommitId, FailureKind, GitMergeProvider, GitReviewProvider, MergePullRequestRequest,
        Operation, PullRequestApproval, RefName, TicketProvider,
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
    AdministrativeReason, CorrelationId, DomainEventId, MergeMethod, ProjectId, Revision, TaskId,
    workflow::TaskLifecycle,
};
use linex_persistence_postgres::PostgresPersistence;
use sqlx::Connection as _;

use super::{
    Fixture, MappedProject, ProviderFixture, StatusCode, ViewerRole, claim_job,
    contracts::{Fault, FixtureControl, external},
    enable_fixture_project, json, migration_connection, qualify_setup_revision, restart_before_job,
    runtime_replica, send,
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
    change_project_method(
        fixture,
        provider,
        mapped,
        &review.body["settings_revision_id"],
    )
    .await;
    invalidate_changed_head(&browser, provider, task).await;
    deliver_and_confirm(&browser, provider, task).await;
    sync_completion(&browser, provider).await;
}

async fn change_project_method(
    fixture: &Fixture,
    provider: &ProviderFixture,
    mapped: &MappedProject,
    pinned_settings: &serde_json::Value,
) {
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
    assert_eq!(settings.body["head"]["id"], *pinned_settings);
    let mut requested = settings.body["head"]["requested"].clone();
    requested["merge_method"] = json!({"mode":"override","value":"rebase"});
    let disabled = send(
        &fixture.app,
        "POST",
        &format!("{}/state", mapped.path),
        &fixture.owner,
        Some(json!({"action":"disable"})),
        &[("If-Match", settings.headers["etag"].to_str().unwrap())],
    )
    .await;
    assert_eq!(disabled.status, StatusCode::OK, "{:?}", disabled.body);
    let changed = send(
        &fixture.app,
        "PATCH",
        &format!("{}/settings", mapped.path),
        &fixture.owner,
        Some(json!({"expected_settings_number": settings.body["head"]["number"], "requested": requested})),
        &[("If-Match", disabled.headers["etag"].to_str().unwrap())],
    ).await;
    assert_eq!(changed.status, StatusCode::OK, "{:?}", changed.body);
    assert_eq!(changed.body["effective"]["merge_method"], "rebase");
    assert_ne!(&changed.body["id"], pinned_settings);
    let project = mapped.path.rsplit('/').next().unwrap().parse().unwrap();
    let revision = Revision::new(changed.body["revision"].as_i64().unwrap()).unwrap();
    qualify_setup_revision(fixture, project, &provider.data, revision, 0x35).await;
    enable_fixture_project(project, "disabled").await;
}

async fn invalidate_changed_head(browser: &Browser<'_>, provider: &ProviderFixture, task: TaskId) {
    let manager = runtime_replica();
    let [route] = manager
        .due_merge_effects()
        .await
        .unwrap()
        .try_into()
        .unwrap();
    let (old, mode) = take_merge(&manager, route).await;
    let input = manager.merge_effect_input(old).await.unwrap().unwrap();
    assert_merge_settings_scope(browser, input.route.project, task).await;
    let repo = provider.data.resource(2, "c");
    let new_head = CommitId::new("e".repeat(40)).unwrap();
    provider.control.set_pull_request_refs(
        &repo,
        input.pull_request.number,
        new_head.clone(),
        input.target,
    );
    effect_due_now(route).await;
    let (lease, _) = take_merge(&manager, route).await;
    assert!(
        !deliver_merge(&*manager, &provider.port, old, mode, &repo)
            .await
            .unwrap()
    );
    assert_merge_effects(task, &["pending"]).await;
    assert!(
        deliver_merge(&*manager, &provider.port, lease, mode, &repo)
            .await
            .unwrap()
    );
    let review = browser.detail().await;
    assert_eq!(review.body["task"]["lifecycle_state"], "awaiting_review");
    assert_eq!(review.body["merge_head"], new_head.as_str());
    assert_merge_effects(task, &["obsolete"]).await;
    assert!(manager.due_merge_effects().await.unwrap().is_empty());
    assert_eq!(provider.control.calls(Operation::GitMerge), 0);
    browser.accept(&browser.fixture.owner).await;
    let job = claim_job(&manager, TaskJobKind::VerifyMerge, task).await;
    let outcome = check(&manager, provider, job, Some(new_head)).await;
    assert!(
        matches!(outcome, ObservationOutcome::Applied(state) if state.lifecycle == TaskLifecycle::Merging)
    );
}

async fn assert_merge_settings_scope(browser: &Browser<'_>, project: ProjectId, task: TaskId) {
    let fixture = browser.fixture;
    let url = std::env::var("LINEX_TEST_DATABASE_RUNTIME_URL").unwrap();
    let mut connection = sqlx::PgConnection::connect(&url).await.unwrap();
    let mut tx = connection.begin().await.unwrap();
    let pinned = browser.detail().await.body["settings_revision_id"]
        .as_str()
        .unwrap()
        .to_owned();
    for (actor, user, task_id, expected) in [
        ("manager", String::new(), task.to_string(), vec![pinned]),
        (
            "manager",
            String::new(),
            TaskId::generate().to_string(),
            vec![],
        ),
        ("", fixture.other_user.to_string(), task.to_string(), vec![]),
    ] {
        sqlx::query(
            "SELECT pg_catalog.set_config('linex.context_mode','tenant',true),
                    pg_catalog.set_config('linex.organization_id',$1,true),
                    pg_catalog.set_config('linex.workflow_project',$2,true),
                    pg_catalog.set_config('linex.correlation_id',$3,true),
                    pg_catalog.set_config('linex.system_actor',$4,true),
                    pg_catalog.set_config('linex.user_id',$5,true),
                    pg_catalog.set_config('linex.merge_settings_task',$6,true),
                    pg_catalog.set_config('linex.platform_admin_id','',true),
                    pg_catalog.set_config('linex.bootstrap_operation','',true),
                    pg_catalog.set_config('linex.eligible_email','',true)",
        )
        .bind(fixture.org.to_string())
        .bind(project.to_string())
        .bind(CorrelationId::generate().to_string())
        .bind(actor)
        .bind(user)
        .bind(task_id)
        .execute(&mut *tx)
        .await
        .unwrap();
        let visible: Vec<String> = sqlx::query_scalar(
            "SELECT id::text FROM linex.project_settings_revisions
             WHERE organization_id=$1 AND project_id=$2",
        )
        .bind(fixture.org.as_uuid())
        .bind(project.as_uuid())
        .fetch_all(&mut *tx)
        .await
        .unwrap();
        assert_eq!(visible, expected);
    }
    tx.rollback().await.unwrap();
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

async fn deliver_and_confirm(browser: &Browser<'_>, provider: &ProviderFixture, task: TaskId) {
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
    wait_for_merge_requirements(browser, provider, &sender, lease).await;
    recover_unsent_marker(browser, provider, &sender, route, task).await;
    drop(sender);
    effect_due_now(route).await;

    let sender = runtime_replica();
    let (lease, mode) = take_merge(&sender, route).await;
    assert_eq!(mode, AdmissionMode::Send);
    let resource = provider.data.resource(2, "c");
    provider
        .control
        .fail_next(Operation::GitMerge, Fault::LoseResponse);
    throttle_next_read(provider, Operation::GitMergeRead).await;
    assert!(
        deliver_merge(&*sender, &provider.port, lease, mode, &resource)
            .await
            .unwrap()
    );
    assert_eq!(provider.control.calls(Operation::GitMerge), 2);
    assert_eq!(
        browser.detail().await.body["task"]["lifecycle_state"],
        "merging"
    );
    assert_merge_effects(task, &["obsolete", "uncertain"]).await;
    assert_rate_schedule(lease, true).await;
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
    let blocked = deliver_merge(&*observer, &provider.port, lease, mode, &resource).await;
    sqlx::raw_sql("ALTER TABLE linex.provider_effects DROP CONSTRAINT fixture_reject_completion")
        .execute(&mut inject)
        .await
        .unwrap();
    assert!(blocked.is_err());
    assert_eq!(
        browser.detail().await.body["task"]["lifecycle_state"],
        "merging"
    );
    assert_merge_effects(task, &["obsolete", "uncertain"]).await;
    assert!(observer.due_effects().await.unwrap().is_empty());
    assert!(
        deliver_merge(&*observer, &provider.port, lease, mode, &resource)
            .await
            .unwrap()
    );
    assert_committed_completion(task, route).await;
    assert_eq!(provider.control.calls(Operation::GitMerge), 2);
    assert_eq!(provider.control.calls(Operation::GitMergeRead), 5);
    let sent = provider.control.merge_request(&resource, route.id).unwrap();
    assert_eq!(sent.method, MergeMethod::Squash);
    assert_eq!(sent.expected_target, provider.data.git_default_ref);
    browser.assert_viewer_sync("sync_pending", "pending").await;
}

async fn wait_for_merge_requirements(
    browser: &Browser<'_>,
    provider: &ProviderFixture,
    manager: &PostgresPersistence,
    mut lease: EffectLease,
) {
    let input = manager.merge_effect_input(lease).await.unwrap().unwrap();
    let repo = provider.data.resource(2, "c");
    let approval = PullRequestApproval {
        reviewer: external("synthetic-repository-reviewer"),
        head: input.pull_request.head.clone(),
        eligible_human: true,
    };
    let number = input.pull_request.number;
    throttle_next_read(provider, Operation::GitMergeRequirements).await;
    assert!(
        deliver_merge(manager, &provider.port, lease, AdmissionMode::Send, &repo)
            .await
            .unwrap()
    );
    assert_rate_schedule(lease, false).await;
    provider
        .control
        .set_merge_requirements(&repo, number, Some(approval.clone()), false, true);
    for _ in 0..6 {
        effect_due_now(lease.route).await;
        (lease, _) = take_merge(manager, lease.route).await;
        assert!(
            deliver_merge(manager, &provider.port, lease, AdmissionMode::Send, &repo)
                .await
                .unwrap()
        );
        assert_eq!(effect_attempts(lease.route).await, 0);
        assert!(manager.due_merge_effects().await.unwrap().is_empty());
    }
    provider
        .control
        .set_merge_requirements(&repo, number, Some(approval), true, true);
    provider.control.set_pull_request_refs(
        &repo,
        number,
        input.pull_request.head.clone(),
        RefName::new("release").unwrap(),
    );
    effect_due_now(lease.route).await;
    (lease, _) = take_merge(manager, lease.route).await;
    assert!(
        deliver_merge(manager, &provider.port, lease, AdmissionMode::Send, &repo)
            .await
            .unwrap()
    );
    assert_eq!(effect_attempts(lease.route).await, 0);
    assert_eq!(provider.control.calls(Operation::GitMerge), 0);
    assert_eq!(
        browser.detail().await.body["task"]["lifecycle_state"],
        "merging"
    );
    provider
        .control
        .set_pull_request_refs(&repo, number, input.pull_request.head, input.target);
}

async fn recover_unsent_marker(
    browser: &Browser<'_>,
    provider: &ProviderFixture,
    manager: &PostgresPersistence,
    route: EffectRoute,
    task: TaskId,
) {
    effect_due_now(route).await;
    let (crashed, mode) = take_merge(manager, route).await;
    assert_eq!(mode, AdmissionMode::Send);
    let input = manager.merge_effect_input(crashed).await.unwrap().unwrap();
    let repo = provider.data.resource(2, "c");
    let context = route.manager_context();
    let observed = provider
        .port
        .observe_merge_requirements(context, &repo, input.pull_request.number)
        .await
        .unwrap()
        .value;
    let actor = AuthenticatedUserContext::from_authenticated_session(
        browser.fixture.owner_user,
        CorrelationId::generate(),
    );
    let grant = authorize_project::<RequestMerge>(manager, actor, input.route.project)
        .await
        .unwrap();
    let request = MergePullRequestRequest {
        repository: repo.clone(),
        number: input.pull_request.number,
        expected_head: input.pull_request.head.clone(),
        expected_target: input.target.clone(),
        method: input.method,
        effect_id: route.id,
        fence: crashed.fence,
    };
    let qualified = qualify_merge_check(input, &repo, observed).unwrap();
    assert!(
        manager
            .admit_merge_send(grant, crashed, qualified)
            .await
            .unwrap()
    );
    assert_eq!(provider.control.calls(Operation::GitMerge), 0);

    effect_due_now(route).await;
    let replacement = runtime_replica();
    let (lease, mode) = take_merge(&replacement, route).await;
    assert_eq!(mode, AdmissionMode::Observe);
    provider
        .control
        .fail_next(Operation::GitMergeRead, Fault::Reject(FailureKind::Missing));
    assert!(
        deliver_merge(&*replacement, &provider.port, lease, mode, &repo)
            .await
            .unwrap()
    );
    assert_merge_effects(task, &["obsolete", "uncertain"]).await;
    assert_eq!(provider.control.calls(Operation::GitMerge), 0);

    effect_due_now(route).await;
    let (lease, mode) = take_merge(&replacement, route).await;
    assert_eq!(mode, AdmissionMode::Observe);
    assert!(
        deliver_merge(&*replacement, &provider.port, lease, mode, &repo)
            .await
            .unwrap()
    );
    let late = provider
        .port
        .merge_pull_request(context, request)
        .await
        .unwrap_err();
    assert_eq!(late.kind, FailureKind::Conflict);
    assert_eq!(effect_attempts(route).await, 1);
}

async fn throttle_next_read(provider: &ProviderFixture, operation: Operation) {
    let mut connection = migration_connection().await;
    let reset: time::OffsetDateTime =
        sqlx::query_scalar("SELECT clock_timestamp()+make_interval(secs=>$1)")
            .bind(if operation == Operation::GitMergeRead {
                600
            } else {
                -60
            })
            .fetch_one(&mut connection)
            .await
            .unwrap();
    provider
        .control
        .set_time(linex_domain::UtcTimestamp::from_offset_datetime(reset).unwrap());
    provider
        .control
        .fail_next(operation, Fault::Reject(FailureKind::Throttled));
}

async fn assert_rate_schedule(lease: EffectLease, reset_is_future: bool) {
    let mut connection = migration_connection().await;
    let mut tx = connection.begin().await.unwrap();
    sqlx::raw_sql(
        "ALTER TABLE linex.provider_effects DISABLE ROW LEVEL SECURITY;
        ALTER TABLE linex.provider_effect_attempts DISABLE ROW LEVEL SECURITY",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    let respected: bool = sqlx::query_scalar(
        "SELECT a.outcome='rate_limited' AND a.retry_after=17
        AND (a.reset_at>clock_timestamp())=$4 AND e.available_at>=a.reset_at
        AND e.available_at>=a.recorded_at+interval '16 seconds'
        FROM linex.provider_effects e JOIN linex.provider_effect_attempts a
          ON (a.organization_id,a.effect_id)=(e.organization_id,e.id)
        WHERE e.organization_id=$1 AND e.id=$2 AND a.fence=$3 AND a.fact='finish'",
    )
    .bind(lease.route.organization.as_uuid())
    .bind(lease.route.id.as_uuid())
    .bind(lease.fence)
    .bind(reset_is_future)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.rollback().await.unwrap();
    assert!(respected);
}

async fn effect_attempts(route: EffectRoute) -> i16 {
    let mut connection = migration_connection().await;
    let mut tx = connection.begin().await.unwrap();
    sqlx::raw_sql("ALTER TABLE linex.provider_effects DISABLE ROW LEVEL SECURITY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let attempts = sqlx::query_scalar(
        "SELECT attempts FROM linex.provider_effects WHERE organization_id=$1 AND id=$2",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.rollback().await.unwrap();
    attempts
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
        let revision = review.body["task"]["revision"].as_i64().unwrap();
        let key = format!("walking-skeleton-merge-{revision}");
        send(
            &self.fixture.app,
            "POST",
            &format!("{}/commands/merge", self.task_url),
            actor,
            Some(json!({"expected_state":"awaiting_review", "expected_head":head})),
            &[
                ("If-Match", review.headers["etag"].to_str().unwrap()),
                ("Idempotency-Key", &key),
            ],
        )
        .await
    }

    async fn accept(&self, actor: &str) -> String {
        let review = self.detail().await;
        let accepted = self
            .command(actor, &review, review.body["merge_head"].as_str().unwrap())
            .await;
        assert_eq!(accepted.status, StatusCode::ACCEPTED, "{:?}", accepted.body);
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
