//! Populated upgrade, real workflow and independent-pool delivery tests.

use super::*;
use crate::context::{begin_provider_effect, begin_provider_effect_dispatch, begin_reconciliation};
use linex_application::{
    BoxFuture, TenantContext,
    ports::providers::{
        CommentRequest, EffectCertainty, EffectDeduplication, EffectReceipt, FailureKind,
        Observation, Operation, PageRequest, ProviderFailure, ProviderKind, ProviderMetadata,
        ProviderPage, ProviderResult, RateObservation, TicketProvider,
    },
    workflow::outbox::{EffectHealthRepository, SyncHealth},
    workflow::{
        outbox::{
            Admission, AdmissionMode, DeliveryCode, DeliveryDisposition, DeliveryResult,
            EffectLease, EffectRecovery, EffectRoute, OutboxRepository, PlatformOutboxRepository,
            RecoveryAction, deliver_completion,
        },
        reconciliation::{CheckpointRoute, ReconciliationRepository},
        transitions::PullRequestObservation,
    },
};
use linex_domain::ProviderEffectId;
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn postgres_m4_5_contract() {
    let f = fixture_through(Some(19)).await;
    eprintln!("M4.5 populated schema-19 upgrade");
    let old = populated_upgrade(&f).await;
    set_test_project_lifecycle(&f, f.config.scope().project_id().unwrap(), "enabled").await;
    eprintln!("M4.5 independent claims, process recovery and completion");
    recover_unknown_send(&f).await;
    observe_completion_over_http(&f).await;
    eprintln!("M4.5 retry, audit and exact scope");
    retry_and_discard(&f, old).await;
    eprintln!("M4.5 missed observation reconciliation");
    let checkpoint = reconcile_missed_observation(&f).await;
    late_issuer_rollback(&f).await;
    unsupported_and_revoked_scope(&f).await;
    stale_write_after_lock_wait(&f).await;
    let retained = TaskId::from_uuid(effect_row(&f, old).await.get("task_id")).unwrap();
    seed_retained_issuers(&f, status(&f, retained).await).await;
    dispatch_plan(&f).await;
    reconcile_retained_pages(&f, checkpoint).await;
    assert_context_cleared(f.first.as_ref()).await;
    assert_context_cleared(f.second.as_ref()).await;
    f.first.close().await;
    f.second.close().await;
}

fn effect_route(f: &Fixture, id: DomainEventId) -> EffectRoute {
    EffectRoute {
        organization: f.owner.organization_id(),
        id: ProviderEffectId::from_uuid(id.as_uuid()).unwrap(),
    }
}

async fn populated_upgrade(f: &Fixture) -> EffectRoute {
    let previous = new_task(f, "schema-19-completed").await;
    let current = DomainEventId::generate();
    let stale = DomainEventId::generate();
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    // This fixture is a retained schema-19 aggregate. The live qualification
    // below exercises the Rust reducer and verified completion entry point.
    let org = f.owner.organization_id().as_uuid();
    let project = previous.project_id.as_uuid();
    let task = previous.id.as_uuid();
    sqlx::query(
        "INSERT INTO linex.task_events (id,organization_id,project_id,task_id,revision,prior_state,
            lifecycle_state,scheduling_status,origin,reason_code,correlation_id,recorded_at)
         VALUES(uuidv7(),$1,$2,$3,2,'queued','completed','not_applicable','github','merged',uuidv7(),clock_timestamp())",
    )
    .bind(org).bind(project).bind(task).execute(&mut *tx).await.unwrap();
    sqlx::query(
        "UPDATE linex.tasks SET lifecycle_state='completed',scheduling_status='not_applicable',pause_reason=NULL,pause_until=NULL,
         revision=2,updated_at=clock_timestamp() WHERE id=$1",
    )
    .bind(task)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO linex.task_transition_intents
           (id,organization_id,project_id,task_id,task_revision,kind,available_at)
         VALUES($4,$1,$2,$3,2,'plane_completed',clock_timestamp()),
               ($5,$1,$2,$3,1,'plane_running',clock_timestamp())",
    )
    .bind(org)
    .bind(project)
    .bind(task)
    .bind(current.as_uuid())
    .bind(stale.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let mut before = migration_connection(&f.migration).await;
    embedded_migrator().run_to(20, &mut before).await.unwrap();
    drop(before);
    seed_retained_setup_operations(f, previous.project_id).await;
    let mut schema_21 = migration_connection(&f.migration).await;
    embedded_migrator()
        .run_to(21, &mut schema_21)
        .await
        .unwrap();
    drop(schema_21);
    let route = effect_route(f, current);
    let stale_route = effect_route(f, stale);
    let before = [
        dispatch_entry(f, route).await,
        dispatch_entry(f, stale_route).await,
    ];
    migrate(
        &required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL"),
        &f.migration,
    )
    .await;
    assert_retained_project_evidence(f, org, project, task).await;
    assert_eq!(
        effect_row(f, route).await.get::<&str, _>("disposition"),
        "pending"
    );
    assert_eq!(
        effect_row(f, stale_route)
            .await
            .get::<&str, _>("disposition"),
        "obsolete"
    );
    assert!(f.first.due_effects().await.unwrap().contains(&route));
    for ((effect, expected_kind), expected_due) in
        [(route, "plane_completed"), (stale_route, "plane_running")]
            .into_iter()
            .zip(before)
    {
        let mut tx = crate::context::begin_provider_effect(&f.second.pool, effect)
            .await
            .unwrap();
        let (kind, due): (String, Option<time::OffsetDateTime>) = sqlx::query_as(
            "SELECT kind,due_at FROM linex.provider_effect_dispatch WHERE organization_id=$1 AND effect_id=$2",
        ).bind(effect.organization.as_uuid()).bind(effect.id.as_uuid()).fetch_one(&mut *tx).await.unwrap();
        assert_eq!((kind.as_str(), due), (expected_kind, expected_due));
    }
    route
}

async fn assert_retained_project_evidence(
    f: &Fixture,
    org: uuid::Uuid,
    project: uuid::Uuid,
    task: uuid::Uuid,
) {
    let mut upgraded =
        crate::context::begin_active_tenant(&f.second.pool, f.grant.tenant_context())
            .await
            .unwrap();
    let project_evidence: (i64, Option<i64>, i64, bool) = sqlx::query_as(
        "SELECT p.latest_setup_number,t.work_item_eligibility_setup_number,g.setup_number,g.invalidated FROM linex.tasks t
         JOIN linex.projects p ON (p.organization_id,p.id)=(t.organization_id,t.project_id)
         JOIN linex.project_task_git_bindings g ON (g.organization_id,g.project_id)=(p.organization_id,p.id)
         WHERE t.organization_id=$1 AND t.project_id=$2 AND t.id=$3",
    )
    .bind(org)
    .bind(project)
    .bind(task)
    .fetch_one(&mut *upgraded)
    .await
    .unwrap();
    assert_eq!(project_evidence, (2, None, 2, false));
    upgraded.commit().await.unwrap();
}

async fn dispatch_entry(f: &Fixture, effect: EffectRoute) -> Option<time::OffsetDateTime> {
    let mut tx = crate::context::begin_provider_effect(&f.first.pool, effect)
        .await
        .unwrap();
    sqlx::query_scalar(
        "SELECT due_at FROM linex.provider_effect_dispatch WHERE organization_id=$1 AND effect_id=$2",
    ).bind(effect.organization.as_uuid()).bind(effect.id.as_uuid()).fetch_one(&mut *tx).await.unwrap()
}

async fn seed_retained_setup_operations(f: &Fixture, project: ProjectId) {
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.config.tenant_context())
        .await
        .unwrap();
    let rows = sqlx::query(
        "INSERT INTO linex.project_setup_operations
         (id,organization_id,project_id,number,actor_user_id,project_revision,settings_id,
          plane_connection_id,plane_connection_revision,plane_credential_version,
          github_connection_id,github_connection_revision,state,fence,attempts,created_at,finished_at)
         SELECT uuidv7(),p.organization_id,p.id,setup.number,$3,p.revision,$4,
          plane.id,plane.revision,plane.current_version_id,github.id,github.revision,
          'canceled',0,0,statement_timestamp(),statement_timestamp()
         FROM linex.projects p JOIN linex.project_provider_mappings m
           ON (m.organization_id,m.project_id)=(p.organization_id,p.id)
         JOIN linex.plane_connections plane ON (plane.organization_id,plane.id)=(m.organization_id,m.plane_connection_id)
         JOIN linex.github_connections github ON (github.organization_id,github.id)=(m.organization_id,m.github_connection_id)
         CROSS JOIN (VALUES (1),(2)) setup(number)
         WHERE p.organization_id=$1 AND p.id=$2",
    )
    .bind(f.owner.organization_id().as_uuid())
    .bind(project.as_uuid())
    .bind(f.user.user_id().as_uuid())
    .bind(f.settings.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap()
    .rows_affected();
    assert_eq!(rows, 2);
    tx.commit().await.unwrap();
}

async fn effect_row(f: &Fixture, route: EffectRoute) -> sqlx::postgres::PgRow {
    let mut tx = begin_provider_effect(&f.first.pool, route).await.unwrap();
    sqlx::query(
        "SELECT project_id,task_id,disposition,send_pending,attempts,fence,comment_id,action_id,
            last_code,available_at,reconciled FROM linex.provider_effects
         WHERE organization_id=$1 AND id=$2",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap()
}

async fn effect_for_completed(f: &Fixture, task: TaskStatus) -> EffectRoute {
    let mut tx = crate::context::begin_active_tenant(&f.first.pool, f.grant.tenant_context())
        .await
        .unwrap();
    let id: uuid::Uuid = sqlx::query_scalar(
        "SELECT id FROM linex.task_transition_intents WHERE task_id=$1 AND task_revision=$2 AND kind='plane_completed'",
    ).bind(task.id.as_uuid()).bind(task.revision.get()).fetch_one(&mut *tx).await.unwrap();
    effect_route(f, DomainEventId::from_uuid(id).unwrap())
}

async fn due_now(f: &Fixture, route: EffectRoute) {
    let mut tx = begin_provider_effect(&f.second.pool, route).await.unwrap();
    let due: time::OffsetDateTime = sqlx::query_scalar(
        "UPDATE linex.provider_effects SET available_at=clock_timestamp()-interval '1 second',
           lease_until=CASE WHEN lease_owner IS NULL THEN NULL ELSE clock_timestamp()-interval '1 second' END
         WHERE organization_id=$1 AND id=$2 RETURNING COALESCE(lease_until,available_at)",
    ).bind(route.organization.as_uuid()).bind(route.id.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    sqlx::query(
        "UPDATE linex.provider_effect_dispatch SET due_at=$3 WHERE organization_id=$1 AND effect_id=$2",
    ).bind(route.organization.as_uuid()).bind(route.id.as_uuid()).bind(due).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
}

async fn take(f: &Fixture, route: EffectRoute, mode: AdmissionMode) -> EffectLease {
    let (lease, actual) = f
        .second
        .claim_effect(route, DomainEventId::generate())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(actual, mode);
    lease
}

fn completion_route(f: &Fixture, task: TaskId, project: ProjectId) -> TaskRoute {
    TaskRoute {
        organization: f.owner.organization_id(),
        project,
        task,
    }
}

async fn issue_then_exit(f: &Fixture, task: TaskStatus, pr: &PullRequestObservation) {
    let task_route = completion_route(f, task.id, task.project_id);
    let fields = [
        ("LINEX_TEST_EFFECT_ORG", task_route.organization.to_string()),
        ("LINEX_TEST_EFFECT_PROJECT", task_route.project.to_string()),
        ("LINEX_TEST_EFFECT_TASK", task_route.task.to_string()),
        (
            "LINEX_TEST_EFFECT_REVISION",
            task.revision.get().to_string(),
        ),
        ("LINEX_TEST_EFFECT_CONNECTION", pr.connection.to_string()),
        ("LINEX_TEST_EFFECT_REPO", pr.repository.as_str().to_owned()),
        ("LINEX_TEST_EFFECT_LINEAGE", pr.lineage.to_string()),
        ("LINEX_TEST_EFFECT_PR", pr.number.to_string()),
        ("LINEX_TEST_EFFECT_HEAD", pr.head.as_str().to_owned()),
    ];
    assert!(
        tokio::task::spawn_blocking(move || {
            Command::new(std::env::current_exe().unwrap())
                .args(["issue_effect_child", "--ignored", "--nocapture"])
                .envs(fields)
                .status()
                .unwrap()
                .success()
        })
        .await
        .unwrap()
    );
}

fn input(name: &str) -> String {
    std::env::var(name).unwrap()
}

#[tokio::test]
#[ignore = "spawned by the outbox contract"]
async fn issue_effect_child() {
    let repository = setup_contract::pool(&required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL"));
    let route = TaskRoute {
        organization: input("LINEX_TEST_EFFECT_ORG").parse().unwrap(),
        project: input("LINEX_TEST_EFFECT_PROJECT").parse().unwrap(),
        task: input("LINEX_TEST_EFFECT_TASK").parse().unwrap(),
    };
    let pr = PullRequestObservation {
        organization: route.organization,
        connection: input("LINEX_TEST_EFFECT_CONNECTION").parse().unwrap(),
        repository: ExternalId::new(input("LINEX_TEST_EFFECT_REPO")).unwrap(),
        lineage: input("LINEX_TEST_EFFECT_LINEAGE").parse().unwrap(),
        number: input("LINEX_TEST_EFFECT_PR").parse().unwrap(),
        head: linex_application::ports::providers::CommitId::new(input("LINEX_TEST_EFFECT_HEAD"))
            .unwrap(),
    };
    let applied = observe_verified_task(
        repository.as_ref(),
        CorrelationId::generate(),
        TaskObservation {
            route,
            expected_revision: Revision::new(input("LINEX_TEST_EFFECT_REVISION").parse().unwrap())
                .unwrap(),
            signal: VerifiedTaskSignal::GitHubMerge(pr),
        },
    )
    .await
    .unwrap();
    assert!(matches!(applied, ObservationOutcome::Applied(_)));
}

async fn recover_unknown_send(f: &Fixture) {
    let (review, pr) = verified_review(f, "m45-process").await;
    issue_then_exit(f, review, &pr).await;
    let completed = status(f, review.id).await;
    assert_eq!(completed.lifecycle, TaskLifecycle::Completed);
    assert_eq!(
        observe(f, completed, VerifiedTaskSignal::GitHubMerge(pr)).await,
        ObservationOutcome::Stale
    );
    let route = effect_for_completed(f, completed).await;
    assert_eq!(intent_count(f, completed.id, "plane_completed").await, 1);

    let other = EffectRoute {
        organization: f.foreign.scope().organization_id(),
        ..route
    };
    assert!(
        f.second
            .claim_effect(other, DomainEventId::generate())
            .await
            .unwrap()
            .is_none()
    );
    let (first, second) = tokio::join!(
        f.first.claim_effect(route, DomainEventId::generate()),
        f.second.claim_effect(route, DomainEventId::generate()),
    );
    let claim = match (first.unwrap(), second.unwrap()) {
        (Some((claim, AdmissionMode::Send)), None) | (None, Some((claim, AdmissionMode::Send))) => {
            claim
        }
        other => panic!("expected only one successful claim, got {other:?}"),
    };
    due_now(f, route).await;
    let file = std::env::temp_dir().join(format!("linex-synthetic-comment-{}", route.id));
    let target = resource(f, "m45-process");
    send_and_kill(route, &file, target.clone()).await;
    assert_eq!(
        effect_row(f, route)
            .await
            .get::<Option<String>, _>("comment_id"),
        None
    );
    assert!(
        !f.first
            .finish_effect(claim, DeliveryResult::Blocked(DeliveryCode::Released))
            .await
            .unwrap()
    );

    due_now(f, route).await;
    let lease = take(f, route, AdmissionMode::Observe).await;
    let provider = FileTicket {
        path: file.clone(),
        resource: target,
        stop_after_acceptance: false,
    };
    assert!(
        deliver_completion(f.second.as_ref(), &provider, lease, AdmissionMode::Observe)
            .await
            .unwrap()
    );
    assert_eq!(
        effect_row(f, route).await.get::<&str, _>("disposition"),
        "succeeded"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 1);
    assert_eq!(status(f, completed.id).await, completed);
    std::fs::remove_file(file).unwrap();
}

async fn observe_completion_over_http(f: &Fixture) {
    let Some(reader) = std::env::var_os("LINEX_TEST_TASK_HTTP_CONTRACT") else {
        return;
    };
    let (review, pr) = verified_review(f, "completion-http").await;
    let ObservationOutcome::Applied(completed) =
        observe(f, review, VerifiedTaskSignal::GitHubMerge(pr)).await
    else {
        panic!("verified merge must complete the HTTP fixture");
    };
    let route = effect_for_completed(f, completed).await;
    let member = f
        .first
        .add_membership_as_owner(
            f.owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("w-member@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(115),
            },
        )
        .await
        .unwrap()
        .membership;
    let roles = authorize_project::<ManageProjectRoleAssignments>(
        f.first.as_ref(),
        f.user,
        completed.project_id,
    )
    .await
    .unwrap();
    f.first
        .add_project_role(
            roles,
            None,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: member.id,
                role: ProjectRole::Viewer,
                idempotency: test_idempotency(116),
            },
        )
        .await
        .unwrap();

    let user = f.member.user_id();
    let result = tokio::task::spawn_blocking(move || {
        Command::new(reader)
            .args([
                "--ignored",
                "--exact",
                "task_read_vertical::completion_health_http_child",
            ])
            .env("LINEX_TEST_TASK_HTTP_ORG", route.organization.to_string())
            .env("LINEX_TEST_SYNC_TASK", completed.id.to_string())
            .env("LINEX_TEST_SYNC_EFFECT", route.id.to_string())
            .env("LINEX_TEST_TASK_HTTP_ACTOR", user.to_string())
            .output()
    })
    .await
    .unwrap()
    .unwrap();
    assert!(
        result.status.success(),
        "completion health HTTP child failed: {}",
        String::from_utf8_lossy(&result.stdout)
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("test result: ok. 1 passed;"));
    let delivery = effect_row(f, route).await;
    assert_eq!(delivery.get::<&str, _>("disposition"), "dead_letter");
    assert_eq!(
        delivery.get::<&str, _>("comment_id"),
        "synthetic-restricted-completion-receipt"
    );
    assert_eq!(status(f, completed.id).await, completed);
    println!("M4.6 completion-health HTTP contract passed");
}

fn resource(f: &Fixture, item: &str) -> Resource {
    Resource {
        scope: ResourceScope {
            organization_id: f.owner.organization_id(),
            connection_id: f.mappings.plane_connection_id,
            namespace: ExternalId::new(format!(
                "{}/{}",
                f.mappings.plane_workspace, f.mappings.plane_project_id
            ))
            .unwrap(),
        },
        id: ExternalId::new(item).unwrap(),
    }
}

async fn send_and_kill(route: EffectRoute, file: &Path, target: Resource) {
    let file = file.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["send_effect_child", "--ignored", "--nocapture"])
            .env("LINEX_TEST_EFFECT_ORG", route.organization.to_string())
            .env("LINEX_TEST_EFFECT_ID", route.id.to_string())
            .env("LINEX_TEST_EFFECT_FILE", file)
            .env(
                "LINEX_TEST_EFFECT_CONNECTION",
                target.scope.connection_id.to_string(),
            )
            .env(
                "LINEX_TEST_EFFECT_NAMESPACE",
                target.scope.namespace.as_str(),
            )
            .env("LINEX_TEST_EFFECT_ITEM", target.id.as_str())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        let found = loop {
            line.clear();
            if stdout.read_line(&mut line).unwrap() == 0 {
                break false;
            }
            if line.contains("synthetic comment accepted") {
                break true;
            }
        };
        let _ = child.kill();
        assert!(!child.wait().unwrap().success());
        assert!(
            found,
            "child never reached the synthetic acceptance boundary"
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
#[ignore = "spawned by the outbox contract"]
async fn send_effect_child() {
    let repository = setup_contract::pool(&required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL"));
    let route = EffectRoute {
        organization: input("LINEX_TEST_EFFECT_ORG").parse().unwrap(),
        id: input("LINEX_TEST_EFFECT_ID").parse().unwrap(),
    };
    let (lease, mode) = repository
        .claim_effect(route, DomainEventId::generate())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(mode, AdmissionMode::Send);
    let provider = FileTicket {
        path: PathBuf::from(input("LINEX_TEST_EFFECT_FILE")),
        resource: Resource {
            scope: ResourceScope {
                organization_id: route.organization,
                connection_id: input("LINEX_TEST_EFFECT_CONNECTION").parse().unwrap(),
                namespace: ExternalId::new(input("LINEX_TEST_EFFECT_NAMESPACE")).unwrap(),
            },
            id: ExternalId::new(input("LINEX_TEST_EFFECT_ITEM")).unwrap(),
        },
        stop_after_acceptance: true,
    };
    deliver_completion(repository.as_ref(), &provider, lease, mode)
        .await
        .unwrap();
}

/// Test-only provider state shared across a deliberate process kill. Append
/// every accepted mutation so the test detects a duplicate without native
/// deduplication. The Manager never reads this file directly.
struct FileTicket {
    path: PathBuf,
    resource: Resource,
    stop_after_acceptance: bool,
}

impl FileTicket {
    fn read(&self, effect: ProviderEffectId) -> ProviderResult<EffectReceipt> {
        let bytes = std::fs::read_to_string(&self.path).unwrap_or_default();
        let row = self.marker(effect);
        let count = bytes.lines().filter(|line| *line == row).count();
        if count == 0 {
            return Err(failed(
                Operation::TicketCommentRead,
                FailureKind::Missing,
                RateObservation::default(),
            ));
        }
        Ok(observed(Operation::TicketCommentRead, effect, count))
    }

    fn marker(&self, effect: ProviderEffectId) -> String {
        format!(
            "{} {} {} {} {effect}",
            self.resource.scope.organization_id,
            self.resource.scope.connection_id,
            self.resource.scope.namespace.as_str(),
            self.resource.id.as_str()
        )
    }
}

fn metadata(operation: Operation, rate: RateObservation) -> ProviderMetadata {
    ProviderMetadata {
        provider: ProviderKind::Ticket,
        operation,
        request_id: None,
        delivery_id: None,
        action_id: None,
        requested_version: None,
        observed_version: None,
        rate,
    }
}

fn failed(operation: Operation, kind: FailureKind, rate: RateObservation) -> ProviderFailure {
    ProviderFailure {
        kind,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(metadata(operation, rate)),
    }
}

fn observed(
    operation: Operation,
    effect: ProviderEffectId,
    sequence: usize,
) -> Observation<EffectReceipt> {
    Observation {
        value: EffectReceipt {
            effect_id: effect,
            provider_id: ExternalId::new(format!("synthetic-comment-{sequence}")).unwrap(),
            deduplication: EffectDeduplication::NotGuaranteed,
        },
        metadata: metadata(operation, RateObservation::default()),
    }
}

impl TicketProvider for FileTicket {
    fn list_work_items<'a>(
        &'a self,
        _: TenantContext,
        _: &'a ResourceScope,
        _: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<WorkItem>>> {
        panic!("completion delivery never lists work items")
    }

    fn read_work_item<'a>(
        &'a self,
        _: TenantContext,
        _: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<WorkItem>> {
        panic!("completion delivery never reads work-item contents")
    }

    fn post_comment(
        &self,
        context: TenantContext,
        request: CommentRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        Box::pin(async move {
            assert_eq!(
                context.organization_id(),
                self.resource.scope.organization_id
            );
            assert_eq!(request.resource, self.resource);
            assert!(
                request
                    .body
                    .as_str()
                    .contains(&format!("linex-effect:{}", request.effect_id))
            );
            let mut file = std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(&self.path)
                .unwrap();
            writeln!(file, "{}", self.marker(request.effect_id)).unwrap();
            file.sync_all().unwrap();
            if self.stop_after_acceptance {
                println!("synthetic comment accepted");
                std::io::stdout().flush().unwrap();
                std::future::pending::<()>().await;
            }
            let receipt = self.read(request.effect_id).unwrap();
            Ok(Observation {
                metadata: metadata(Operation::TicketComment, RateObservation::default()),
                ..receipt
            })
        })
    }

    fn observe_comment<'a>(
        &'a self,
        context: TenantContext,
        resource: &'a Resource,
        effect: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        Box::pin(async move {
            assert_eq!(
                context.organization_id(),
                self.resource.scope.organization_id
            );
            assert_eq!(resource, &self.resource);
            self.read(effect)
        })
    }
}

struct LossWithAction<'a>(&'a FileTicket);

impl TicketProvider for LossWithAction<'_> {
    fn list_work_items<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<WorkItem>>> {
        self.0.list_work_items(context, scope, page)
    }

    fn read_work_item<'a>(
        &'a self,
        context: TenantContext,
        resource: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<WorkItem>> {
        self.0.read_work_item(context, resource)
    }

    fn post_comment(
        &self,
        context: TenantContext,
        request: CommentRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        Box::pin(async move {
            let accepted = self.0.post_comment(context, request).await?;
            let mut metadata = accepted.metadata;
            metadata.action_id = Some(accepted.value.provider_id);
            Err(ProviderFailure {
                kind: FailureKind::Transient,
                certainty: EffectCertainty::Unknown,
                metadata: Box::new(metadata),
            })
        })
    }

    fn observe_comment<'a>(
        &'a self,
        context: TenantContext,
        resource: &'a Resource,
        effect: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        self.0.observe_comment(context, resource, effect)
    }
}

fn retry_request(
    f: &Fixture,
    route: EffectRoute,
    fence: i64,
    action: RecoveryAction,
) -> EffectRecovery {
    EffectRecovery {
        route,
        project: f.config.scope().project_id().unwrap(),
        expected_fence: fence,
        action,
        reason: linex_domain::AdministrativeReason::new("Synthetic operator recovery").unwrap(),
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "qualifies one retained effect across delivery, retry, discard and audit"
)]
async fn retry_and_discard(f: &Fixture, route: EffectRoute) {
    use linex_application::workflow::queries::TaskQueries as _;
    assert!(linex_domain::AdministrativeReason::new("  ").is_err());
    assert_eq!(
        f.first
            .effect_health(f.source, route)
            .await
            .unwrap()
            .unwrap()
            .sync,
        SyncHealth::Pending
    );
    let historic = TaskId::from_uuid(effect_row(f, route).await.get("task_id")).unwrap();
    let completed = status(f, historic).await;
    assert_eq!(completed.lifecycle, TaskLifecycle::Completed);
    let projected = f.second.viewer_task(f.view, historic).await.unwrap().task;
    assert_eq!(projected.status.lifecycle, TaskLifecycle::Completed);
    assert_eq!(projected.sync.unwrap().status, SyncHealth::Pending);

    let lease = take(f, route, AdmissionMode::Send).await;
    let discard = retry_request(f, route, lease.fence, RecoveryAction::Discard);
    assert_eq!(
        f.second.recover_effect(f.admin, discard.clone()).await,
        Err(TenancyFailure::Forbidden.into())
    );
    let foreign_project = EffectRecovery {
        project: f.foreign.scope().project_id().unwrap(),
        ..discard.clone()
    };
    assert_eq!(
        f.second
            .recover_effect(f.scoped_admin, foreign_project)
            .await,
        Err(TenancyFailure::NotFound.into())
    );
    assert_eq!(
        f.second.recover_effect(f.scoped_admin, discard).await,
        Err(WorkflowFailure::Conflict)
    );

    assert!(matches!(
        f.first
            .admit_effect(lease, AdmissionMode::Send)
            .await
            .unwrap(),
        Admission::Ready(_)
    ));
    let reset = linex_domain::UtcTimestamp::from_offset_datetime(
        sqlx::query_scalar("SELECT clock_timestamp()+interval '1 hour'")
            .fetch_one(&f.first.pool)
            .await
            .unwrap(),
    )
    .unwrap();
    assert!(
        f.first
            .finish_effect(
                lease,
                DeliveryResult::Rejected {
                    code: DeliveryCode::RateLimited,
                    rate: RateObservation {
                        reset_at: Some(reset),
                        ..RateObservation::default()
                    }
                }
            )
            .await
            .unwrap()
    );
    let limited = effect_row(f, route).await;
    assert_eq!(limited.get::<&str, _>("last_code"), "rate_limited");
    assert_eq!(
        limited.get::<time::OffsetDateTime, _>("available_at"),
        reset.as_offset_datetime()
    );
    assert_eq!(status(f, historic).await, completed);
    due_now(f, route).await;
    let lease = take(f, route, AdmissionMode::Send).await;
    assert!(matches!(
        f.first
            .admit_effect(lease, AdmissionMode::Send)
            .await
            .unwrap(),
        Admission::Ready(_)
    ));
    assert!(
        f.first
            .finish_effect(
                lease,
                DeliveryResult::Rejected {
                    code: DeliveryCode::Forbidden,
                    rate: RateObservation::default()
                }
            )
            .await
            .unwrap()
    );
    assert_eq!(
        effect_row(f, route).await.get::<&str, _>("disposition"),
        "dead_letter"
    );
    assert_eq!(status(f, historic).await, completed);

    let retry = retry_request(f, route, lease.fence, RecoveryAction::Retry);
    let (a, b) = tokio::join!(
        f.first.recover_effect(f.scoped_admin, retry.clone()),
        f.second.recover_effect(f.scoped_admin, retry),
    );
    assert!(matches!(
        (a, b),
        (
            Ok(DeliveryDisposition::Pending),
            Err(WorkflowFailure::Conflict)
        ) | (
            Err(WorkflowFailure::Conflict),
            Ok(DeliveryDisposition::Pending)
        )
    ));
    let fence: i64 = effect_row(f, route).await.get("fence");
    assert_eq!(
        f.second
            .recover_effect(
                f.scoped_admin,
                retry_request(f, route, fence, RecoveryAction::Discard)
            )
            .await,
        Ok(DeliveryDisposition::Discarded)
    );
    assert_eq!(status(f, historic).await, completed);
    assert!(!f.second.due_effects().await.unwrap().contains(&route));
    let projected = f.second.viewer_task(f.view, historic).await.unwrap().task;
    assert_eq!(projected.status.lifecycle, TaskLifecycle::Completed);
    assert_eq!(projected.sync.unwrap().status, SyncHealth::Failed);
    assert_eq!(
        f.first
            .effect_health(f.source, route)
            .await
            .unwrap()
            .unwrap()
            .sync,
        SyncHealth::Failed
    );
    let mut connection = migration_connection(&f.migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.audit_events NO FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let records: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT action,before_state->>'disposition',after_state->>'disposition',reason
         FROM linex.audit_events WHERE target_type='provider_effect' AND target_id=$1 ORDER BY occurred_at",
    ).bind(route.id.as_uuid()).fetch_all(&mut *tx).await.unwrap();
    assert_eq!(
        records,
        vec![
            (
                "outbox.retry".into(),
                "dead_letter".into(),
                "pending".into(),
                "Synthetic operator recovery".into()
            ),
            (
                "outbox.discard".into(),
                "pending".into(),
                "discarded".into(),
                "Synthetic operator recovery".into()
            ),
        ]
    );
    tx.rollback().await.unwrap();
}

async fn expire_checkpoint(f: &Fixture, route: CheckpointRoute) {
    let mut tx = begin_reconciliation(&f.first.pool, route).await.unwrap();
    let due: time::OffsetDateTime = sqlx::query_scalar(
        "UPDATE linex.provider_reconciliation SET available_at=clock_timestamp()-interval '1 second',
         lease_until=CASE WHEN lease_owner IS NULL THEN NULL ELSE clock_timestamp()-interval '1 second' END
         WHERE organization_id=$1 AND id=$2 RETURNING COALESCE(lease_until,available_at)",
    ).bind(route.organization.as_uuid()).bind(route.id.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    sqlx::query(
        "UPDATE linex.provider_reconciliation_dispatch SET due_at=$3 WHERE organization_id=$1 AND checkpoint_id=$2",
    ).bind(route.organization.as_uuid()).bind(route.id.as_uuid()).bind(due).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
}

#[allow(
    clippy::too_many_lines,
    reason = "the same uncertain effect crosses the complete checkpoint recovery path"
)]
async fn reconcile_missed_observation(f: &Fixture) -> CheckpointRoute {
    let (review, pr) = verified_review(f, "m45-gap").await;
    let completed = applied(observe(f, review, VerifiedTaskSignal::GitHubMerge(pr)).await);
    let route = effect_for_completed(f, completed).await;
    let file = std::env::temp_dir().join(format!("linex-synthetic-comment-{}", route.id));
    let provider = FileTicket {
        path: file.clone(),
        resource: resource(f, "m45-gap"),
        stop_after_acceptance: false,
    };
    let lease = take(f, route, AdmissionMode::Send).await;
    assert!(
        deliver_completion(
            f.first.as_ref(),
            &LossWithAction(&provider),
            lease,
            AdmissionMode::Send
        )
        .await
        .unwrap()
    );
    let uncertain = effect_row(f, route).await;
    assert_eq!(uncertain.get::<&str, _>("disposition"), "uncertain");
    assert_eq!(uncertain.get::<&str, _>("action_id"), "synthetic-comment-1");
    assert_eq!(status(f, completed.id).await, completed);

    // Hide the accepted comment during this window. A partial or temporarily
    // absent observation cannot cause a second mutation.
    let delayed = file.with_extension("delayed");
    std::fs::rename(&file, &delayed).unwrap();
    for _ in 1..linex_application::workflow::outbox::MAX_ATTEMPTS {
        due_now(f, route).await;
        let lease = take(f, route, AdmissionMode::Observe).await;
        assert!(
            deliver_completion(f.second.as_ref(), &provider, lease, AdmissionMode::Observe)
                .await
                .unwrap()
        );
    }
    assert!(!file.exists());
    let exhausted = effect_row(f, route).await;
    assert_eq!(exhausted.get::<&str, _>("disposition"), "dead_letter");
    assert!(exhausted.get::<bool, _>("send_pending"));
    std::fs::rename(delayed, &file).unwrap();

    let mut tx = begin_provider_effect_dispatch(&f.first.pool).await.unwrap();
    let payload: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.provider_effects")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(payload, 0);
    tx.commit().await.unwrap();

    let mut migration = migration_connection(&f.migration).await;
    let mut tx = migration.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.provider_reconciliation NO FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let id: uuid::Uuid = sqlx::query_scalar(
        "SELECT id FROM linex.provider_reconciliation WHERE organization_id=$1 AND project_id=$2",
    )
    .bind(route.organization.as_uuid())
    .bind(completed.project_id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    tx.rollback().await.unwrap();
    let checkpoint = CheckpointRoute {
        organization: route.organization,
        id: DomainEventId::from_uuid(id).unwrap(),
    };
    expire_checkpoint(f, checkpoint).await;
    assert!(
        f.first
            .due_checkpoints()
            .await
            .unwrap()
            .contains(&checkpoint)
    );
    let (first, second) = tokio::join!(
        f.first
            .claim_checkpoint(checkpoint, DomainEventId::generate()),
        f.second
            .claim_checkpoint(checkpoint, DomainEventId::generate()),
    );
    let abandoned = match (first.unwrap(), second.unwrap()) {
        (Some(lease), None) | (None, Some(lease)) => lease,
        other => panic!("expected exactly one checkpoint owner, got {other:?}"),
    };
    expire_checkpoint(f, checkpoint).await;
    let recovered = f
        .second
        .claim_checkpoint(checkpoint, DomainEventId::generate())
        .await
        .unwrap()
        .unwrap();
    assert!(recovered.fence > abandoned.fence);
    assert!(!f.first.reconcile_page(abandoned).await.unwrap());
    interrupted_page(f, recovered, route).await;
    assert!(f.second.reconcile_page(recovered).await.unwrap());
    assert!(!f.first.reconcile_page(recovered).await.unwrap());
    assert!(effect_row(f, route).await.get::<bool, _>("reconciled"));
    due_now(f, route).await;
    let lease = take(f, route, AdmissionMode::Observe).await;
    assert!(
        deliver_completion(f.first.as_ref(), &provider, lease, AdmissionMode::Observe)
            .await
            .unwrap()
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 1);
    assert_eq!(
        effect_row(f, route).await.get::<&str, _>("disposition"),
        "succeeded"
    );
    assert_eq!(status(f, completed.id).await, completed);
    std::fs::remove_file(file).unwrap();
    checkpoint
}

async fn late_issuer_rollback(f: &Fixture) {
    let (review, pr) = verified_review(f, "m45-late-rollback").await;
    let mut connection = migration_connection(&f.migration).await;
    connection
        .execute(
            "ALTER TABLE linex.provider_effect_dispatch ADD CONSTRAINT outbox_fixture_late_abort
         CHECK (due_at IS NULL) NOT VALID",
        )
        .await
        .unwrap();
    let result = observe_verified_task(
        f.second.as_ref(),
        CorrelationId::generate(),
        TaskObservation {
            route: completion_route(f, review.id, review.project_id),
            expected_revision: review.revision,
            signal: VerifiedTaskSignal::GitHubMerge(pr.clone()),
        },
    )
    .await;
    connection
        .execute(
            "ALTER TABLE linex.provider_effect_dispatch DROP CONSTRAINT outbox_fixture_late_abort",
        )
        .await
        .unwrap();
    assert!(result.is_err());
    assert_eq!(status(f, review.id).await, review);
    assert_eq!(intent_count(f, review.id, "plane_completed").await, 0);
    let finished = applied(observe(f, review, VerifiedTaskSignal::GitHubMerge(pr)).await);
    let effect = effect_for_completed(f, finished).await;
    assert!(f.second.due_effects().await.unwrap().contains(&effect));
    let lease = take(f, effect, AdmissionMode::Send).await;
    let new_mapping = DomainEventId::generate().to_string();
    remap_plane_project(f, &new_mapping).await;
    assert_eq!(
        f.first
            .admit_effect(lease, AdmissionMode::Send)
            .await
            .unwrap(),
        Admission::Blocked(DeliveryCode::MissingScope),
    );
    assert!(
        f.first
            .finish_effect(lease, DeliveryResult::Blocked(DeliveryCode::MissingScope))
            .await
            .unwrap()
    );
    remap_plane_project(f, &f.mappings.plane_project_id).await;
    assert_eq!(status(f, finished.id).await, finished);
}

async fn remap_plane_project(f: &Fixture, external_id: &str) {
    let mut connection = migration_connection(&f.migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute(
        "ALTER TABLE linex.plane_discovered_projects NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.project_provider_mappings NO FORCE ROW LEVEL SECURITY",
    )
    .await
    .unwrap();
    let scope = f.config.scope();
    sqlx::query(
        "INSERT INTO linex.plane_discovered_projects (organization_id,connection_id,operation_id,external_id,display_name)
         VALUES($1,$2,$3,$4,'Synthetic replacement') ON CONFLICT DO NOTHING",
    ).bind(scope.organization_id().as_uuid()).bind(f.mappings.plane_connection_id.as_uuid())
    .bind(f.mappings.plane_discovery_id.as_uuid()).bind(external_id).execute(&mut *tx).await.unwrap();
    assert_eq!(sqlx::query(
        "UPDATE linex.project_provider_mappings SET plane_project_id=$3 WHERE organization_id=$1 AND project_id=$2",
    ).bind(scope.organization_id().as_uuid()).bind(scope.project_id().unwrap().as_uuid())
    .bind(external_id).execute(&mut *tx).await.unwrap().rows_affected(), 1);
    tx.execute(
        "SET CONSTRAINTS ALL IMMEDIATE;
         ALTER TABLE linex.plane_discovered_projects FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.project_provider_mappings FORCE ROW LEVEL SECURITY",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

async fn unsupported_and_revoked_scope(f: &Fixture) {
    let (review, pr) = verified_review(f, "m45-unsupported-version").await;
    let completed = applied(observe(f, review, VerifiedTaskSignal::GitHubMerge(pr)).await);
    let route = effect_for_completed(f, completed).await;
    let mut tx = begin_provider_effect(&f.first.pool, route).await.unwrap();
    assert!(
        sqlx::query("UPDATE linex.provider_effects SET payload_version=2 WHERE id=$1")
            .bind(route.id.as_uuid())
            .execute(&mut *tx)
            .await
            .is_err()
    );
    tx.rollback().await.unwrap();
    let mut connection = migration_connection(&f.migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.provider_effects NO FORCE ROW LEVEL SECURITY")
        .await
        .unwrap();
    sqlx::query("UPDATE linex.provider_effects SET payload_version=2 WHERE id=$1")
        .bind(route.id.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.execute("SET CONSTRAINTS ALL IMMEDIATE; ALTER TABLE linex.provider_effects FORCE ROW LEVEL SECURITY").await.unwrap();
    tx.commit().await.unwrap();
    assert!(
        f.second
            .claim_effect(route, DomainEventId::generate())
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        effect_row(f, route).await.get::<&str, _>("last_code"),
        "unsupported_version"
    );
    assert_eq!(status(f, completed.id).await, completed);

    let (review, pr) = verified_review(f, "m45-revoked-scope").await;
    let completed = applied(observe(f, review, VerifiedTaskSignal::GitHubMerge(pr)).await);
    let route = effect_for_completed(f, completed).await;
    let lease = take(f, route, AdmissionMode::Send).await;
    let reason = AdministrativeReason::new("Synthetic lifecycle barrier").unwrap();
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
        f.first
            .admit_effect(lease, AdmissionMode::Send)
            .await
            .unwrap(),
        Admission::Blocked(DeliveryCode::Forbidden)
    );
    assert!(
        f.first
            .finish_effect(lease, DeliveryResult::Blocked(DeliveryCode::Forbidden))
            .await
            .unwrap()
    );
    f.second
        .transition_organization(
            f.scoped_admin,
            &reason,
            suspended.revision,
            OrganizationState::Active,
        )
        .await
        .unwrap();
    assert_eq!(status(f, completed.id).await, completed);
    assert_eq!(
        effect_row(f, route).await.get::<&str, _>("disposition"),
        "dead_letter"
    );
}

async fn seed_retained_issuers(f: &Fixture, from: TaskStatus) {
    let mut connection = migration_connection(&f.migration).await;
    let mut tx = connection.begin().await.unwrap();
    tx.execute(
        "ALTER TABLE linex.tasks NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_events NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_transition_intents NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.provider_effects NO FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.provider_effect_dispatch NO FORCE ROW LEVEL SECURITY",
    )
    .await
    .unwrap();
    sqlx::query(
        "WITH retained AS (
            INSERT INTO linex.tasks (id,organization_id,project_id,plane_connection_id,plane_discovery_id,
                plane_workspace,plane_project_id,plane_work_item_id,settings_revision_id,settings_number,
                lifecycle_state,scheduling_status,revision,created_at,updated_at)
            SELECT uuidv7(),t.organization_id,t.project_id,t.plane_connection_id,t.plane_discovery_id,
                t.plane_workspace,t.plane_project_id,'m45-plan-'||n,t.settings_revision_id,t.settings_number,
                CASE WHEN n<=20 THEN 'completed' ELSE 'canceled' END,
                'not_applicable',1,transaction_timestamp(),transaction_timestamp()
            FROM linex.tasks t CROSS JOIN generate_series(1,10000) n WHERE t.id=$1
            RETURNING organization_id,project_id,id,plane_connection_id,plane_workspace,plane_project_id,lifecycle_state
         ), issued AS (
            INSERT INTO linex.task_events (id,organization_id,project_id,task_id,revision,lifecycle_state,
                scheduling_status,origin,reason_code,correlation_id,recorded_at)
            SELECT uuidv7(),organization_id,project_id,id,1,lifecycle_state,'not_applicable',
                CASE WHEN lifecycle_state='completed' THEN 'github' ELSE 'manager' END,
                CASE WHEN lifecycle_state='completed' THEN 'merged' ELSE 'scale_fixture' END,
                $2,transaction_timestamp()
            FROM retained RETURNING organization_id,project_id,task_id,revision,lifecycle_state
         ), intent AS (
            INSERT INTO linex.task_transition_intents (id,organization_id,project_id,task_id,task_revision,kind,available_at)
            SELECT uuidv7(),organization_id,project_id,task_id,revision,
                CASE WHEN lifecycle_state='completed' THEN 'plane_completed' ELSE 'plane_clear_transient' END,
                transaction_timestamp()
            FROM issued RETURNING id,organization_id,project_id,task_id,task_revision,kind,available_at
         ), effect AS (
            INSERT INTO linex.provider_effects
            (organization_id,id,project_id,task_id,task_revision,kind,payload_version,plane_connection_id,
                plane_workspace,plane_project_id,available_at,disposition,send_pending,last_code)
            SELECT i.organization_id,i.id,i.project_id,i.task_id,i.task_revision,i.kind,1,r.plane_connection_id,
                r.plane_workspace,r.plane_project_id,i.available_at,
                CASE WHEN i.kind='plane_completed' THEN 'dead_letter' ELSE 'deferred' END,
                i.kind='plane_completed', CASE WHEN i.kind='plane_completed' THEN 'exhausted' END
            FROM intent i JOIN retained r ON r.id=i.task_id RETURNING organization_id,id,kind
         )
         INSERT INTO linex.provider_effect_dispatch (organization_id,effect_id,kind)
         SELECT organization_id,id,kind FROM effect",
    ).bind(from.id.as_uuid()).bind(CorrelationId::generate().as_uuid()).execute(&mut *tx).await.unwrap();
    tx.execute(
        "SET CONSTRAINTS ALL IMMEDIATE;
         ALTER TABLE linex.tasks FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_events FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.task_transition_intents FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.provider_effects FORCE ROW LEVEL SECURITY;
         ALTER TABLE linex.provider_effect_dispatch FORCE ROW LEVEL SECURITY",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

async fn dispatch_plan(f: &Fixture) {
    let mut connection = migration_connection(&f.migration).await;
    connection
        .execute("ANALYZE linex.provider_effect_dispatch; ANALYZE linex.provider_effects")
        .await
        .unwrap();
    let mut tx = begin_provider_effect_dispatch(&f.second.pool)
        .await
        .unwrap();
    let plan: Vec<String> = sqlx::query_scalar(
        "EXPLAIN SELECT organization_id,effect_id FROM linex.provider_effect_dispatch
         WHERE kind='plane_completed' AND due_at<=clock_timestamp()
         ORDER BY due_at,effect_id LIMIT 16",
    )
    .fetch_all(&mut *tx)
    .await
    .unwrap();
    let plan = plan.join("\n");
    assert!(plan.contains("provider_effect_dispatch_due"), "{plan}");
    assert!(
        !plan.contains("Seq Scan on provider_effect_dispatch"),
        "{plan}"
    );
    tx.commit().await.unwrap();
}

async fn interrupted_page(
    f: &Fixture,
    lease: linex_application::workflow::reconciliation::CheckpointLease,
    effect: EffectRoute,
) {
    let route = lease.route;
    let mut tx = begin_reconciliation(&f.first.pool, route).await.unwrap();
    assert!(
        sqlx::query(
            "UPDATE linex.provider_reconciliation SET cursor_id=$3,cursor_until=clock_timestamp()
         WHERE organization_id=$1 AND id=$2",
        )
        .bind(route.organization.as_uuid())
        .bind(route.id.as_uuid())
        .bind(DomainEventId::generate().as_uuid())
        .execute(&mut *tx)
        .await
        .is_err()
    );
    tx.rollback().await.unwrap();
    let mut tx = begin_reconciliation(&f.first.pool, route).await.unwrap();
    sqlx::query(
        "UPDATE linex.provider_reconciliation SET cursor_id=$3,cursor_until=clock_timestamp()-interval '1 second'
         WHERE organization_id=$1 AND id=$2",
    ).bind(route.organization.as_uuid()).bind(route.id.as_uuid()).bind(effect.id.as_uuid())
      .execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();

    let mut connection = migration_connection(&f.migration).await;
    connection.execute(
        "ALTER TABLE linex.provider_reconciliation_dispatch ADD CONSTRAINT reconciliation_fixture_abort
         CHECK (due_at < clock_timestamp()) NOT VALID",
    ).await.unwrap();
    let result = f.second.reconcile_page(lease).await;
    connection.execute(
        "ALTER TABLE linex.provider_reconciliation_dispatch DROP CONSTRAINT reconciliation_fixture_abort",
    ).await.unwrap();
    assert!(result.is_err());
    let row = effect_row(f, effect).await;
    assert_eq!(row.get::<&str, _>("disposition"), "dead_letter");
    assert!(!row.get::<bool, _>("reconciled"));
}

async fn stale_write_after_lock_wait(f: &Fixture) {
    let (review, pr) = verified_review(f, "m45-lock-wait").await;
    let completed = applied(observe(f, review, VerifiedTaskSignal::GitHubMerge(pr)).await);
    let route = effect_for_completed(f, completed).await;
    let lease = take(f, route, AdmissionMode::Send).await;
    assert!(matches!(
        f.first
            .admit_effect(lease, AdmissionMode::Send)
            .await
            .unwrap(),
        Admission::Ready(_)
    ));
    let mut tx = begin_provider_effect(&f.first.pool, route).await.unwrap();
    sqlx::query(
        "SELECT id FROM linex.provider_effects WHERE organization_id=$1 AND id=$2 FOR UPDATE",
    )
    .bind(route.organization.as_uuid())
    .bind(route.id.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let other = Arc::clone(&f.second);
    let late = tokio::spawn(async move {
        other
            .finish_effect(
                lease,
                DeliveryResult::Confirmed(ExternalId::new("late-result").unwrap()),
            )
            .await
    });
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE wait_event_type='Lock'
                 AND $1=ANY(pg_blocking_pids(pid)))",
            )
            .bind(blocker)
            .fetch_one(&f.first.pool)
            .await
            .unwrap();
            if waiting {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    sqlx::query("UPDATE linex.provider_effects SET lease_until=clock_timestamp()-interval '1 second' WHERE id=$1")
        .bind(route.id.as_uuid()).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    assert!(!late.await.unwrap().unwrap());
    let row = effect_row(f, route).await;
    assert!(row.get::<bool, _>("send_pending"));
    assert_eq!(row.get::<Option<String>, _>("comment_id"), None);
    assert_eq!(status(f, completed.id).await, completed);
}

async fn reconcile_retained_pages(f: &Fixture, route: CheckpointRoute) {
    let mut tx = begin_reconciliation(&f.first.pool, route).await.unwrap();
    let plan: Vec<String> = sqlx::query_scalar(
        "EXPLAIN SELECT e.id FROM linex.provider_effects e
         JOIN linex.provider_reconciliation c
          ON (c.organization_id,c.project_id,c.plane_connection_id,c.plane_workspace,c.plane_project_id)=
             (e.organization_id,e.project_id,e.plane_connection_id,e.plane_workspace,e.plane_project_id)
         WHERE c.organization_id=$1 AND c.id=$2 AND e.id>$3 AND e.kind='plane_completed'
           AND e.disposition='dead_letter' AND e.send_pending AND e.last_code='exhausted' AND NOT e.reconciled
         ORDER BY e.id LIMIT 17",
    )
    .bind(route.organization.as_uuid()).bind(route.id.as_uuid()).bind(uuid::Uuid::nil())
    .fetch_all(&mut *tx).await.unwrap();
    assert!(
        plan.join("\n").contains("provider_effects_reconcile_page"),
        "{plan:?}"
    );
    tx.commit().await.unwrap();

    expire_checkpoint(f, route).await;
    for (repository, remaining, cursor_present) in
        [(f.first.as_ref(), 4, true), (f.second.as_ref(), 0, false)]
    {
        let lease = repository
            .claim_checkpoint(route, DomainEventId::generate())
            .await
            .unwrap()
            .unwrap();
        assert!(repository.reconcile_page(lease).await.unwrap());
        let mut tx = begin_reconciliation(&repository.pool, route).await.unwrap();
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM linex.provider_effects
             WHERE kind='plane_completed' AND disposition='dead_letter' AND send_pending
               AND last_code='exhausted' AND NOT reconciled",
        )
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        let stored: bool = sqlx::query_scalar(
            "SELECT cursor_id IS NOT NULL FROM linex.provider_reconciliation WHERE id=$1",
        )
        .bind(route.id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        assert_eq!((count, stored), (remaining, cursor_present));
        tx.commit().await.unwrap();
    }
    assert!(!f.first.due_checkpoints().await.unwrap().contains(&route));
}
