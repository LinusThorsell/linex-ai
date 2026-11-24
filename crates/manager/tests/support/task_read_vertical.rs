//! Session-authenticated task HTTP requests through the real runtime role.
use std::time::Duration;

use axum::{
    Router,
    body::{Body, BodyDataStream},
    http::{Request, StatusCode},
};
use futures_util::StreamExt as _;
use linex_application::{
    AuthenticatedUserContext, ConfigureProjectSettings, StartTask, ViewProjectOperationalStatus,
    authorize_project,
    project_settings::ProjectSettingsRepository,
    workflow::{CommandRecord, TaskSeed, WorkflowRepository},
};
use linex_domain::{
    CorrelationId, DomainEventId, TaskId,
    workflow::{TaskCommandKind, WorkflowOrigin},
};
use serde_json::json;
use tower::ServiceExt as _;
use tracing::instrument::WithSubscriber as _;

use super::{Fixture, send, trace_capture::CaptureWriter};

#[path = "task_plane_refresh.rs"]
mod plane_refresh;

const PRIVATE_FILTER: &str = "synthetic-private-task-filter-821";
const PRIVATE_PATH: &str = "synthetic-malformed-task-id-822";
const PRIVATE_INSTRUCTION: &str = "synthetic-source-canary";
const PRIVATE_IDEMPOTENCY_KEY: &str = "synthetic-private-task-key-823";
const PRIVATE_REPLAY_ID: &str = "synthetic-private-task-replay-824";

pub(super) async fn exercise(
    f: &Fixture,
    project_url: &str,
    connection: &str,
    discovery: &str,
    plane_project: &str,
) -> TaskId {
    let capture = CaptureWriter::default();
    let subscriber =
        linex_manager::telemetry::subscriber("linex_manager=trace", capture.clone()).unwrap();
    let task = exercise_task(f, project_url, connection, discovery, plane_project)
        .with_subscriber(subscriber)
        .await;
    let trace = capture.output();
    assert!(trace.contains("http_request"));
    assert!(
        trace.contains("/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/steer")
    );
    assert!(trace.contains("/api/v1/organizations/{organization_id}/tasks/{task_id}/stream"));
    for private in [
        PRIVATE_FILTER,
        PRIVATE_PATH,
        PRIVATE_INSTRUCTION,
        PRIVATE_IDEMPOTENCY_KEY,
        PRIVATE_REPLAY_ID,
        f.owner.strip_prefix("linex_session=").unwrap(),
    ] {
        assert!(
            !trace.contains(private),
            "private input appeared in task tracing"
        );
    }
    task
}

async fn exercise_task(
    f: &Fixture,
    project_url: &str,
    connection: &str,
    discovery: &str,
    plane_project: &str,
) -> TaskId {
    let settings_url = format!("{project_url}/settings");
    let settings = send(&f.app, "GET", &settings_url, &f.owner, None, &[]).await;
    assert_eq!(settings.status, StatusCode::OK);
    let saved = send(
        &f.app,
        "PATCH",
        &settings_url,
        &f.owner,
        Some(json!({"expected_settings_number":null,"requested":settings.body["initial"]})),
        &[("If-Match", settings.headers["etag"].to_str().unwrap())],
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    let project = project_url.rsplit('/').next().unwrap().parse().unwrap();
    let actor = AuthenticatedUserContext::from_authenticated_session(
        f.owner_user,
        CorrelationId::generate(),
    );
    let configurator = authorize_project::<ConfigureProjectSettings>(f.p.as_ref(), actor, project)
        .await
        .unwrap();
    let head = f.p.current(configurator).await.unwrap().head.unwrap();
    let grant = authorize_project::<StartTask>(f.p.as_ref(), actor, project)
        .await
        .unwrap();
    let id = TaskId::generate();
    let seed = TaskSeed {
        id,
        plane_connection: connection.parse().unwrap(),
        plane_discovery: discovery.parse().unwrap(),
        plane_workspace: "ingress-team".into(),
        plane_project: plane_project.into(),
        plane_work_item: "synthetic-task-api-item".into(),
        settings_revision: head.id,
        settings_number: head.number,
    };
    f.p.create_task(grant, seed.clone()).await.unwrap();
    let collection = format!("/api/v1/organizations/{}/tasks", f.org);
    let item = format!("{collection}/{id}");
    let page = send(
        &f.app,
        "GET",
        &format!("{collection}?search=synthetic-task"),
        &f.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(page.status, StatusCode::OK, "{:?}", page.body);
    assert_eq!(page.body["items"][0]["id"], id.to_string());
    assert_eq!(page.body["items"][0]["scheduling"]["status"], "paused");
    assert!(page.body["items"][0]["settings_revision_id"].is_null());
    let denied = send(&f.app, "GET", &item, &f.other, None, &[]).await;
    assert_eq!(denied.status, StatusCode::NOT_FOUND);
    let detail = send(&f.app, "GET", &item, &f.owner, None, &[]).await;
    assert_eq!(detail.headers["etag"], "\"rev-1\"");
    let timeline = send(
        &f.app,
        "GET",
        &format!("{item}/events"),
        &f.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(timeline.body["items"][0]["revision"], 1);
    assert!(timeline.body["items"][0].get("actor_user_id").is_none());

    let admin_task =
        f.p.create_task(
            grant,
            TaskSeed {
                id: TaskId::generate(),
                plane_work_item: "synthetic-platform-audited-item".into(),
                ..seed
            },
        )
        .await
        .unwrap();
    task_cursor_scope(f, id).await;
    task_request_privacy(f, &item).await;
    exercise_admin_task(f, admin_task.id).await;

    cancel_with_stream(f, &item).await;
    timeline_cursors(f, &item).await;
    bounded_replay(f, project, id, &item).await;
    role_and_stream_controls(f, project, id, &item).await;
    id
}

async fn task_cursor_scope(f: &Fixture, task: TaskId) {
    let collection = format!("/api/v1/organizations/{}/tasks", f.org);
    let first = send(
        &f.app,
        "GET",
        &format!("{collection}?search=%20SYNTHETIC%20&limit=1"),
        &f.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(first.status, StatusCode::OK);
    let cursor = first.body["next_cursor"]
        .as_str()
        .expect("cursor for a second task");
    let next = send(
        &f.peer,
        "GET",
        &format!("{collection}?search=synthetic&limit=1&cursor={cursor}"),
        &f.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(next.status, StatusCode::OK);
    assert_ne!(next.body["items"][0]["id"], first.body["items"][0]["id"]);

    let second = send(&f.app, "POST", "/api/v1/admin/organizations", &f.admin,
        Some(json!({"display_name":"Task cursor isolation fixture","first_owner_email":"git-api-owner@example.invalid"})),
        &[("Idempotency-Key", "task-cursor-second-organization")],
    ).await;
    assert_eq!(second.status, StatusCode::CREATED);
    let foreign = format!(
        "/api/v1/organizations/{}/tasks",
        second.body["organization"]["id"].as_str().unwrap()
    );
    let own_page = send(&f.peer, "GET", &foreign, &f.owner, None, &[]).await;
    assert_eq!(own_page.status, StatusCode::OK);
    assert_eq!(own_page.body["items"], json!([]));

    let admin = collection.replacen("/api/v1/organizations/", "/api/v1/admin/organizations/", 1);
    let reason = [("X-Linex-Admin-Reason", "Synthetic task cursor support")];
    let admin_page = send(&f.app, "GET", &admin, &f.admin, None, &reason).await;
    assert_eq!(admin_page.status, StatusCode::OK);
    for (path, cookie, headers) in [
        (
            format!("{collection}?search={PRIVATE_FILTER}&cursor={cursor}"),
            &f.owner,
            &[][..],
        ),
        (
            format!("{foreign}?search=synthetic&cursor={cursor}"),
            &f.owner,
            &[][..],
        ),
        (
            format!("{admin}?search=synthetic&cursor={cursor}"),
            &f.admin,
            &reason[..],
        ),
    ] {
        let denied = send(&f.peer, "GET", &path, cookie, None, headers).await;
        assert_eq!(denied.status, StatusCode::BAD_REQUEST);
        assert_eq!(denied.body["error"]["code"], "invalid_request");
        assert!(!denied.body.to_string().contains(cursor));
        assert!(!denied.body.to_string().contains(PRIVATE_FILTER));
    }
    for path in [
        format!("{foreign}/{task}"),
        format!("{collection}/{PRIVATE_PATH}"),
    ] {
        let denied = send(&f.peer, "GET", &path, &f.owner, None, &[]).await;
        assert_eq!(denied.status, StatusCode::NOT_FOUND);
        assert_eq!(denied.body["error"]["code"], "not_found");
        assert!(!denied.body.to_string().contains(PRIVATE_PATH));
        assert!(!denied.body.to_string().contains(&task.to_string()));
    }
}

async fn task_request_privacy(f: &Fixture, task_url: &str) {
    let failed = send(
        &f.app,
        "POST",
        &format!("{task_url}/commands/steer"),
        &f.owner,
        Some(json!({"expected_state":"queued","instruction":PRIVATE_INSTRUCTION})),
        &[
            ("If-Match", "\"rev-1\""),
            ("Idempotency-Key", PRIVATE_IDEMPOTENCY_KEY),
        ],
    )
    .await;
    assert_eq!(failed.status, StatusCode::CONFLICT);
    assert_eq!(failed.body["error"]["code"], "invalid_transition");
    assert!(!failed.body.to_string().contains(PRIVATE_INSTRUCTION));
    assert!(!failed.body.to_string().contains(PRIVATE_IDEMPOTENCY_KEY));
    let mut stream = stream(
        &f.peer,
        &format!("{task_url}/stream"),
        &f.owner,
        Some(PRIVATE_REPLAY_ID),
    )
    .await;
    let reset = frame(&mut stream).await;
    assert!(reset.contains("event: resync"));
    assert!(!reset.contains(PRIVATE_REPLAY_ID));
    assert_closed(&mut stream).await;
}

async fn exercise_admin_task(f: &Fixture, task: TaskId) {
    const REASON: (&str, &str) = (
        "X-Linex-Admin-Reason",
        "Synthetic cross-tenant task support",
    );
    let item = format!("/api/v1/admin/organizations/{}/tasks/{task}", f.org);
    let missing = send(&f.app, "GET", &item, &f.admin, None, &[]).await;
    assert_eq!(missing.status, StatusCode::BAD_REQUEST);
    assert_eq!(missing.body["error"]["code"], "invalid_request");
    let denied = send(&f.app, "GET", &item, &f.owner, None, &[REASON]).await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let detail = send(&f.peer, "GET", &item, &f.admin, None, &[REASON]).await;
    assert_eq!(detail.status, StatusCode::OK);
    assert_eq!(detail.body["task"]["id"], task.to_string());

    let stream_path = format!("{item}/stream");
    let mut live = connect_stream(&f.peer, &stream_path, &f.admin, None, &[REASON]).await;
    let initial = frame(&mut live).await;
    assert!(initial.contains("event: task_snapshot"));
    assert_eq!(event_revision(&initial), 1);

    let command = format!("{item}/commands/cancel");
    let etag = detail.headers["etag"].to_str().unwrap();
    let key = ("Idempotency-Key", "synthetic-task-admin-cancel");
    let previous = ("If-Match", etag);
    let intent = json!({"expected_state":"queued"});
    let accepted = send(
        &f.app,
        "POST",
        &command,
        &f.admin,
        Some(intent.clone()),
        &[REASON, key, previous],
    )
    .await;
    assert_eq!(accepted.status, StatusCode::ACCEPTED, "{:?}", accepted.body);
    let operation = accepted.body["operation_url"].as_str().unwrap();
    assert_eq!(accepted.headers["location"], operation);
    assert!(operation.starts_with(&format!("{item}/operations/")));

    let response = send(&f.peer, "GET", operation, &f.admin, None, &[REASON]).await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.body["state"], "applied");
    assert_eq!(response.body["task_url"], item);
    let replay = send(
        &f.peer,
        "POST",
        &command,
        &f.admin,
        Some(intent.clone()),
        &[REASON, key, previous],
    )
    .await;
    assert_eq!(replay.status, StatusCode::ACCEPTED);
    assert_eq!(replay.body, accepted.body);
    let conflict = send(
        &f.peer,
        "POST",
        &command,
        &f.admin,
        Some(intent),
        &[(REASON.0, "Changed synthetic audit reason"), key, previous],
    )
    .await;
    assert_eq!(conflict.status, StatusCode::CONFLICT);
    assert_eq!(conflict.body["error"]["code"], "idempotency_key_reused");

    let changed = frame(&mut live).await;
    assert!(changed.contains("event: task_event"));
    let change = event_data(&changed);
    assert_eq!(change["event"]["revision"], 2);
    assert_eq!(change["command_id"], accepted.body["operation_id"]);
}

async fn bounded_replay(f: &Fixture, project: linex_domain::ProjectId, task: TaskId, item: &str) {
    let path = format!("{item}/stream");
    let mut slow = stream(&f.app, &path, &f.owner, None).await;
    let mut unread = stream(&f.peer, &path, &f.owner, None).await;
    let original = frame(&mut slow).await;
    assert!(original.contains("event: task_snapshot"));
    append_steering_history(f, project, task, 2).await;
    let first_event = frame(&mut slow).await;
    assert!(first_event.contains("event: task_event"));
    assert_eq!(event_revision(&first_event), event_revision(&original) + 1);
    // Leave one event buffered while the reader falls beyond the replay cap.
    append_steering_history(f, project, task, 966).await;
    let boundary = read_stream_snapshot(f, &path).await;
    let mut paused = stream(&f.peer, &path, &f.owner, Some(event_id(&boundary))).await;
    append_steering_history(f, project, task, 34).await;

    let first_revision = event_revision(&boundary) + 1;
    for revision in first_revision..first_revision + 34 {
        let event = frame(&mut paused).await;
        assert!(event.contains("event: task_event"));
        assert_eq!(event_revision(&event), revision);
    }
    assert!(frame(&mut paused).await.contains("event: task_snapshot"));

    let after_stall = frame(&mut slow).await;
    assert!(after_stall.contains("event: resync"));
    assert_closed(&mut slow).await;
    assert!(frame(&mut unread).await.contains("event: resync"));
    assert_closed(&mut unread).await;
    let mut too_old = stream(&f.peer, &path, &f.owner, Some(event_id(&original))).await;
    assert!(frame(&mut too_old).await.contains("event: resync"));
    assert_closed(&mut too_old).await;
}

async fn read_stream_snapshot(f: &Fixture, path: &str) -> String {
    let mut live = stream(&f.app, path, &f.owner, None).await;
    let snapshot = frame(&mut live).await;
    assert!(snapshot.contains("event: task_snapshot"));
    snapshot
}

pub(super) fn event_id(frame: &str) -> &str {
    frame
        .lines()
        .find_map(|line| line.strip_prefix("id: "))
        .unwrap()
}

fn event_revision(frame: &str) -> i64 {
    event_data(frame)["revision"].as_i64().unwrap()
}

pub(super) fn event_data(frame: &str) -> serde_json::Value {
    let json = frame
        .lines()
        .find_map(|line| line.strip_prefix("data: "))
        .unwrap();
    serde_json::from_str(json).unwrap()
}

fn fixture_input(key: &str) -> String {
    std::env::var(key).expect("isolated task HTTP fixture input")
}

struct TaskHttpClients {
    writer: linex_persistence_postgres::PostgresPersistence,
    organization: linex_domain::OrganizationId,
    cookie: String,
    first: Router,
    second: Router,
    _shutdown: [tokio::sync::watch::Sender<bool>; 2],
}

async fn task_http_clients(session_byte: u8) -> TaskHttpClients {
    task_http_clients_with_refresh(session_byte, None).await
}

async fn task_http_clients_with_refresh(
    session_byte: u8,
    refresh: Option<
        std::sync::Arc<linex_application::workflow::plane_refresh::BrowserPlaneRefreshService>,
    >,
) -> TaskHttpClients {
    use super::{
        Configuration, GitHubOAuthAdapter, GitHubOAuthEndpoints, ManagerConfig,
        peer_task_replica_with_refresh, session,
    };
    use linex_persistence_postgres::{
        ConnectionSecurity, PostgresPersistence, RuntimeDatabaseOptions, RuntimePoolConfig,
    };
    use std::sync::Arc;

    let url = fixture_input("LINEX_TEST_DATABASE_RUNTIME_URL");
    let writer = PostgresPersistence::connect_lazy(
        RuntimeDatabaseOptions::parse(&url, ConnectionSecurity::Production).unwrap(),
        RuntimePoolConfig::new(4).unwrap(),
    )
    .unwrap();
    let cookie = session(
        &writer,
        fixture_input("LINEX_TEST_TASK_HTTP_ACTOR").parse().unwrap(),
        session_byte,
    )
    .await;
    let login = Arc::new(
        GitHubOAuthAdapter::new(
            "unused-client".into(),
            "unused-synthetic-secret".into(),
            "2026-03-10".into(),
            GitHubOAuthEndpoints::github_com(),
        )
        .unwrap(),
    );
    let loaded = ManagerConfig::load(&Configuration, &Configuration).unwrap();
    let (first, first_stop) =
        peer_task_replica_with_refresh(&url, login.clone(), &loaded.config, refresh.clone());
    let (second, second_stop) =
        peer_task_replica_with_refresh(&url, login, &loaded.config, refresh);
    TaskHttpClients {
        writer,
        organization: fixture_input("LINEX_TEST_TASK_HTTP_ORG").parse().unwrap(),
        cookie,
        first,
        second,
        _shutdown: [first_stop, second_stop],
    }
}

#[tokio::test]
#[ignore = "runs against verified completion issued by the PostgreSQL integration harness"]
async fn completion_health_http_child() {
    let TaskHttpClients {
        writer,
        organization,
        cookie,
        first,
        second,
        _shutdown,
    } = task_http_clients(0x78).await;
    let route = linex_application::workflow::outbox::EffectRoute {
        organization,
        id: fixture_input("LINEX_TEST_SYNC_EFFECT").parse().unwrap(),
    };
    let task: TaskId = fixture_input("LINEX_TEST_SYNC_TASK").parse().unwrap();
    let detail = format!("/api/v1/organizations/{organization}/tasks/{task}");
    let stream_path = format!("{detail}/stream");

    let pending = send(&first, "GET", &detail, &cookie, None, &[]).await;
    assert_eq!(pending.status, StatusCode::OK);
    assert_eq!(pending.body["lifecycle_state"], "completed");
    assert_eq!(
        pending.body["plane_sync"],
        json!({"status":"sync_pending","disposition":"pending","diagnostic_code":null})
    );
    let mut live = stream(&second, &stream_path, &cookie, None).await;
    let initial = frame(&mut live).await;
    assert!(initial.contains("event: task_snapshot"));
    assert_eq!(event_data(&initial), pending.body);

    reject_completion_delivery(&writer, route).await;

    let failed = send(&first, "GET", &detail, &cookie, None, &[]).await;
    assert_eq!(failed.status, StatusCode::OK);
    assert_eq!(failed.headers["etag"], pending.headers["etag"]);
    let mut expected = pending.body;
    expected["plane_sync"] =
        json!({"status":"sync_failed","disposition":"dead_letter","diagnostic_code":"unsupported"});
    assert_eq!(failed.body, expected);
    assert!(
        !failed
            .body
            .to_string()
            .contains(RESTRICTED_COMPLETION_RECEIPT)
    );
    let replacement = frame(&mut live).await;
    assert!(replacement.contains("event: task_snapshot"));
    assert_eq!(event_id(&replacement), event_id(&initial));
    assert!(!replacement.contains(RESTRICTED_COMPLETION_RECEIPT));
    assert_eq!(event_data(&replacement), expected);

    let mut resumed = stream(&first, &stream_path, &cookie, Some(event_id(&initial))).await;
    let current = frame(&mut resumed).await;
    assert!(current.contains("event: task_snapshot"));
    assert_eq!(event_id(&current), event_id(&initial));
    assert_eq!(event_data(&current), expected);
}

#[tokio::test]
#[ignore = "runs with the PostgreSQL integration harness's late audit failure"]
async fn task_command_rollback_http_child() {
    let clients = task_http_clients(0x7b).await;
    let target = clients.task("LINEX_TEST_TASK_HTTP_RECOVERY");
    let before = target.detail().await;
    for (command, key) in [
        ("start", "synthetic-http-start"),
        ("cancel", "synthetic-http-cancel-0"),
    ] {
        let rejected = target
            .post(command, &before, key, json!({"expected_state":"queued"}))
            .await;
        assert_eq!(rejected.status, StatusCode::BAD_REQUEST);
        assert_eq!(rejected.body["error"]["code"], "invalid_request");
        assert!(!rejected.headers.contains_key("location"));
        assert!(rejected.body.get("operation_id").is_none());
        let after = target.detail().await;
        assert_eq!(after.headers["etag"], before.headers["etag"]);
        assert_eq!(after.body, before.body);
    }
}

#[tokio::test]
#[ignore = "runs against task states issued by the PostgreSQL integration harness"]
async fn task_commands_http_child() {
    let clients = task_http_clients(0x79).await;
    let recovery = clients.task("LINEX_TEST_TASK_HTTP_RECOVERY");
    exercise_recovery_commands(&recovery).await;
    let steer = clients.task("LINEX_TEST_TASK_HTTP_STEER");
    exercise_steer(&steer).await;
    let merge = clients.task("LINEX_TEST_TASK_HTTP_MERGE");
    exercise_merge(&merge).await;

    for fixture in [
        "LINEX_TEST_TASK_HTTP_BLOCKED",
        "LINEX_TEST_TASK_HTTP_EXPIRED_SETUP",
        "LINEX_TEST_TASK_HTTP_SUPERSEDED_SETUP",
    ] {
        assert_start_not_ready(&clients.task(fixture)).await;
    }
}

#[tokio::test]
#[ignore = "runs after the PostgreSQL integration harness commits GitHub removal"]
async fn task_git_removal_http_child() {
    let clients = task_http_clients(0x7c).await;
    assert_start_not_ready(&clients.task("LINEX_TEST_TASK_HTTP_GIT_REMOVED")).await;
}

async fn assert_start_not_ready(target: &CommandTarget<'_>) {
    let before = target.detail().await;
    assert_eq!(before.body["allowed_actions"], json!(["cancel"]));
    let failed = target
        .post(
            "start",
            &before,
            "synthetic-http-blocked",
            json!({"expected_state":"queued"}),
        )
        .await;
    assert_eq!(failed.status, StatusCode::CONFLICT);
    assert_eq!(failed.body["error"]["code"], "project_not_ready");
    assert_eq!(failed.headers["etag"], before.headers["etag"]);
    assert_eq!(failed.headers["x-linex-allowed-actions"], "cancel");
}

#[tokio::test]
#[ignore = "runs against operation outcomes committed by the PostgreSQL integration harness"]
async fn settled_task_operations_http_child() {
    let clients = task_http_clients(0x7a).await;
    let target = clients.task("LINEX_TEST_TASK_HTTP_RECOVERY");
    for (fixture, kind, state, error) in [
        (
            "LINEX_TEST_TASK_HTTP_SUPERSEDED",
            "continue",
            "superseded",
            None,
        ),
        (
            "LINEX_TEST_TASK_HTTP_FAILED",
            "retry",
            "failed",
            Some("task_work_failed"),
        ),
        ("LINEX_TEST_TASK_HTTP_APPLIED", "restart", "applied", None),
    ] {
        let id: DomainEventId = fixture_input(fixture).parse().unwrap();
        let reply = target.operation(&id.to_string()).await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.body["id"], id.to_string());
        assert_eq!(reply.body["kind"], kind);
        assert_eq!(reply.body["state"], state);
        assert_eq!(reply.body["error_code"], json!(error));
        assert_eq!(reply.body["task_url"], target.path);
        assert!(!reply.body.to_string().contains("unsupported_payload"));
        let timestamp = |key| {
            serde_json::from_value::<linex_domain::UtcTimestamp>(reply.body[key].clone()).unwrap()
        };
        assert!(timestamp("settled_at") >= timestamp("accepted_at"));
    }
    for guessed in [
        DomainEventId::generate().to_string(),
        "malformed".to_owned(),
    ] {
        let reply = target.operation(&guessed).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
        assert_eq!(reply.body["error"]["code"], "not_found");
    }
}

struct CommandTarget<'a> {
    clients: &'a TaskHttpClients,
    path: String,
}

impl TaskHttpClients {
    fn task(&self, key: &str) -> CommandTarget<'_> {
        let task: TaskId = fixture_input(key).parse().unwrap();
        CommandTarget {
            clients: self,
            path: format!("/api/v1/organizations/{}/tasks/{task}", self.organization),
        }
    }
}

impl CommandTarget<'_> {
    async fn operation(&self, id: &str) -> super::Reply {
        send(
            &self.clients.second,
            "GET",
            &format!("{}/operations/{id}", self.path),
            &self.clients.cookie,
            None,
            &[],
        )
        .await
    }

    async fn detail(&self) -> super::Reply {
        let reply = send(
            &self.clients.second,
            "GET",
            &format!("{}/details", self.path),
            &self.clients.cookie,
            None,
            &[],
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK);
        reply
    }

    async fn post(
        &self,
        command: &str,
        before: &super::Reply,
        key: &str,
        intent: serde_json::Value,
    ) -> super::Reply {
        send(
            &self.clients.first,
            "POST",
            &format!("{}/commands/{command}", self.path),
            &self.clients.cookie,
            Some(intent),
            &[
                ("If-Match", before.headers["etag"].to_str().unwrap()),
                ("Idempotency-Key", key),
            ],
        )
        .await
    }

    async fn accepted(
        &self,
        reply: &super::Reply,
        kind: &str,
        state: &str,
        previous: &super::Reply,
    ) {
        assert_eq!(reply.status, StatusCode::ACCEPTED, "{:?}", reply.body);
        let url = reply.body["operation_url"].as_str().unwrap();
        assert_eq!(reply.headers["location"], url);
        let next = previous.body["task"]["revision"].as_i64().unwrap() + 1;
        assert_eq!(reply.body["accepted_revision"], next);
        let operation = send(
            &self.clients.second,
            "GET",
            url,
            &self.clients.cookie,
            None,
            &[],
        )
        .await;
        assert_eq!(operation.status, StatusCode::OK);
        assert_eq!(operation.body["id"], reply.body["operation_id"]);
        assert_eq!(operation.body["kind"], kind);
        assert_eq!(operation.body["state"], state);
        assert_eq!(operation.body["task_url"], self.path);
        assert_eq!(operation.body["accepted_revision"], next);
    }
}

async fn exercise_recovery_commands(target: &CommandTarget<'_>) {
    let queued = target.detail().await;
    let intent = json!({"expected_state":"queued"});
    let started = target
        .post("start", &queued, "synthetic-http-start", intent.clone())
        .await;
    target
        .accepted(&started, "continue", "accepted", &queued)
        .await;
    let replay = target
        .post("continue", &queued, "synthetic-http-start", intent)
        .await;
    assert_eq!(replay.status, started.status);
    assert_eq!(replay.body, started.body);

    for (index, (from, action)) in [("queued", "retry"), ("revision_queued", "restart")]
        .into_iter()
        .enumerate()
    {
        let before = target.detail().await;
        let cancel = target
            .post(
                "cancel",
                &before,
                &format!("synthetic-http-cancel-{index}"),
                json!({"expected_state":from}),
            )
            .await;
        target.accepted(&cancel, "cancel", "applied", &before).await;
        let canceled = target.detail().await;
        let recovery = target
            .post(
                action,
                &canceled,
                &format!("synthetic-http-{action}"),
                json!({"expected_state":"canceled"}),
            )
            .await;
        target
            .accepted(&recovery, action, "accepted", &canceled)
            .await;
    }
}

async fn exercise_steer(target: &CommandTarget<'_>) {
    let before = target.detail().await;
    let input =
        |instruction: &str| json!({"expected_state":"awaiting_review","instruction":instruction});
    let key = "synthetic-http-steer-key";
    let first = target
        .post(
            "steer",
            &before,
            key,
            input("  Synthetic direction\r\nAdd a test.  "),
        )
        .await;
    target.accepted(&first, "steer", "accepted", &before).await;
    let replay = target
        .post(
            "steer",
            &before,
            key,
            input("Synthetic direction\nAdd a test."),
        )
        .await;
    assert_eq!(replay.status, first.status);
    assert_eq!(replay.body, first.body);
    let changed = target
        .post("steer", &before, key, input("A different direction"))
        .await;
    assert_eq!(changed.status, StatusCode::CONFLICT);
    assert_eq!(changed.body["error"]["code"], "idempotency_key_reused");
}

async fn exercise_merge(target: &CommandTarget<'_>) {
    let before = target.detail().await;
    let head = before.body["merge_head"].as_str().unwrap();
    let body = |expected_head: &str| json!({"expected_state":"awaiting_review","expected_head":expected_head});
    let key = "synthetic-http-merge-key";
    let wrong = target
        .post("merge", &before, key, body(&"0".repeat(40)))
        .await;
    assert_eq!(wrong.status, StatusCode::CONFLICT);
    assert_eq!(wrong.headers["etag"], before.headers["etag"]);
    let accepted = target.post("merge", &before, key, body(head)).await;
    target
        .accepted(&accepted, "merge", "accepted", &before)
        .await;

    let queued = target.detail().await;
    let cancel = target
        .post(
            "cancel",
            &queued,
            "synthetic-http-cancel-merge",
            json!({"expected_state":"merge_queued"}),
        )
        .await;
    target.accepted(&cancel, "cancel", "applied", &queued).await;
    let canceled = target.detail().await;
    assert_eq!(canceled.body["allowed_actions"], json!(["restart"]));
    let supplied = target
        .post(
            "retry",
            &canceled,
            "synthetic-http-retained-retry",
            json!({"expected_state":"canceled","branch_verified":true}),
        )
        .await;
    assert_eq!(supplied.status, StatusCode::BAD_REQUEST);
    let retry = target
        .post(
            "retry",
            &canceled,
            "synthetic-http-retained-retry",
            json!({"expected_state":"canceled"}),
        )
        .await;
    assert_eq!(retry.status, StatusCode::CONFLICT);
    assert_eq!(retry.body["error"]["code"], "project_not_ready");
    let restart = target
        .post(
            "restart",
            &canceled,
            "synthetic-http-retained-restart",
            json!({"expected_state":"canceled"}),
        )
        .await;
    target
        .accepted(&restart, "restart", "accepted", &canceled)
        .await;
}

const RESTRICTED_COMPLETION_RECEIPT: &str = "synthetic-restricted-completion-receipt";

async fn reject_completion_delivery(
    writer: &linex_persistence_postgres::PostgresPersistence,
    route: linex_application::workflow::outbox::EffectRoute,
) {
    use linex_application::{
        ports::providers::{ExternalId, RateObservation},
        workflow::outbox::{
            Admission, AdmissionMode, DeliveryCode, DeliveryResult, OutboxRepository,
        },
    };
    let (lease, mode) = writer
        .claim_effect(route, DomainEventId::generate())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(mode, AdmissionMode::Send);
    assert!(matches!(
        writer.admit_effect(lease, mode).await.unwrap(),
        Admission::Ready(_)
    ));
    assert!(
        writer
            .record_comment_receipt(
                lease,
                ExternalId::new(RESTRICTED_COMPLETION_RECEIPT).unwrap()
            )
            .await
            .unwrap()
    );
    assert!(matches!(
        writer
            .admit_effect(lease, AdmissionMode::Observe)
            .await
            .unwrap(),
        Admission::Ready(_)
    ));
    assert!(
        writer
            .finish_effect(
                lease,
                DeliveryResult::Uncertain {
                    code: DeliveryCode::Unsupported,
                    rate: RateObservation::default(),
                    action: None,
                }
            )
            .await
            .unwrap()
    );
}

async fn timeline_cursors(f: &Fixture, item: &str) {
    let events = format!("{item}/events");
    let first = send(
        &f.app,
        "GET",
        &format!("{events}?limit=1"),
        &f.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.body["items"][0]["revision"], 1);
    let cursor = first.body["next_cursor"].as_str().unwrap();
    let continued = send(
        &f.peer,
        "GET",
        &format!("{events}?limit=1&cursor={cursor}"),
        &f.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(continued.status, StatusCode::OK);
    assert_eq!(continued.body["items"][0]["revision"], 2);
    assert!(continued.body["next_cursor"].is_null());

    for invalid in [
        format!("{item}/details/events?cursor={cursor}"),
        format!("{events}?cursor=invalid"),
        format!("{events}?cursor={}", "a".repeat(513)),
    ] {
        let rejected = send(&f.peer, "GET", &invalid, &f.owner, None, &[]).await;
        assert_eq!(rejected.status, StatusCode::BAD_REQUEST);
        assert_eq!(rejected.body["error"]["code"], "invalid_request");
    }
}

async fn cancel_with_stream(f: &Fixture, item: &str) {
    let path = format!("{item}/stream");
    let mut initial = stream(&f.app, &path, &f.owner, None).await;
    let command = format!("{item}/commands/cancel");
    let headers = [
        ("If-Match", "\"rev-1\""),
        ("Idempotency-Key", "task-http-cancel-001"),
    ];
    let body = json!({"expected_state":"queued"});
    let accepted = send(
        &f.app,
        "POST",
        &command,
        &f.owner,
        Some(body.clone()),
        &headers,
    )
    .await;
    assert_eq!(accepted.status, StatusCode::ACCEPTED, "{:?}", accepted.body);
    // The connect transaction observed revision 1. Commit revision 2 before
    // polling the body to exercise the initial snapshot/catch-up handoff.
    let snapshot = frame(&mut initial).await;
    assert!(snapshot.contains("event: task_snapshot"));
    assert!(snapshot.contains("\"lifecycle_state\":\"queued\""));
    let resume = event_id(&snapshot);
    let replay = send(&f.app, "POST", &command, &f.owner, Some(body), &headers).await;
    assert_eq!(replay.body, accepted.body);
    let conflict = send(
        &f.app,
        "POST",
        &command,
        &f.owner,
        Some(json!({"expected_state":"canceled"})),
        &headers,
    )
    .await;
    assert_eq!(conflict.status, StatusCode::CONFLICT);
    assert_eq!(conflict.body["error"]["code"], "idempotency_key_reused");
    let operation = accepted.body["operation_url"].as_str().unwrap();
    assert_eq!(accepted.headers["location"], operation);
    let status = send(&f.app, "GET", operation, &f.owner, None, &[]).await;
    assert_eq!(status.status, StatusCode::OK);
    assert_eq!(status.body["state"], "applied");
    let admin_operation =
        operation.replacen("/api/v1/organizations/", "/api/v1/admin/organizations/", 1);
    let ordinary_admin = send(&f.app, "GET", operation, &f.admin, None, &[]).await;
    assert_eq!(ordinary_admin.status, StatusCode::NOT_FOUND);
    let scoped_admin = send(
        &f.peer,
        "GET",
        &admin_operation,
        &f.admin,
        None,
        &[("X-Linex-Admin-Reason", "Synthetic operation review")],
    )
    .await;
    assert_eq!(scoped_admin.status, StatusCode::OK);
    assert_eq!(scoped_admin.body["id"], status.body["id"]);
    let stale = send(
        &f.app,
        "POST",
        &command,
        &f.owner,
        Some(json!({"expected_state":"queued"})),
        &[
            ("If-Match", "\"rev-1\""),
            ("Idempotency-Key", "task-http-stale-001"),
        ],
    )
    .await;
    assert_eq!(stale.status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(stale.body["error"]["code"], "revision_conflict");
    assert_eq!(stale.headers["etag"], "\"rev-2\"");
    let wrong_state = send(
        &f.app,
        "POST",
        &command,
        &f.owner,
        Some(json!({"expected_state":"queued"})),
        &[
            ("If-Match", "\"rev-2\""),
            ("Idempotency-Key", "task-http-wrong-state-001"),
        ],
    )
    .await;
    assert_eq!(wrong_state.status, StatusCode::CONFLICT);
    assert_eq!(wrong_state.body["error"]["code"], "invalid_transition");
    assert_eq!(wrong_state.headers["etag"], "\"rev-2\"");
    assert!(wrong_state.headers.contains_key("x-linex-allowed-actions"));
    let mut replay = stream(&f.peer, &path, &f.owner, Some(resume)).await;
    let committed = frame(&mut replay).await;
    assert!(committed.contains("event: task_event"));
    assert!(committed.contains("\"lifecycle_state\":\"canceled\""));
    assert_eq!(frame(&mut initial).await, committed);
    let mut invalid = stream(&f.peer, &path, &f.owner, Some("invalid")).await;
    assert!(frame(&mut invalid).await.contains("event: resync"));
    assert!(invalid.next().await.is_none());
}

async fn role_and_stream_controls(
    f: &Fixture,
    project: linex_domain::ProjectId,
    id: TaskId,
    item: &str,
) {
    let members = format!("/api/v1/organizations/{}/members", f.org);
    let member = send(
        &f.app,
        "POST",
        &members,
        &f.owner,
        Some(json!({"email":"git-api-other@example.invalid","role":"member"})),
        &[("Idempotency-Key", "task-http-other-member")],
    )
    .await;
    assert_eq!(member.status, StatusCode::CREATED);
    let unassigned = send(&f.peer, "GET", item, &f.other, None, &[]).await;
    assert_eq!(unassigned.status, StatusCode::NOT_FOUND);

    let roles = format!("/api/v1/projects/{project}/roles");
    let developer = send(
        &f.app,
        "POST",
        &roles,
        &f.owner,
        Some(json!({"organization_membership_id":member.body["id"],"role":"developer"})),
        &[("Idempotency-Key", "task-http-role-developer")],
    )
    .await;
    assert_eq!(developer.status, StatusCode::CREATED);
    let details_stream = format!("{item}/details/stream");
    let mut source = stream(&f.peer, &details_stream, &f.other, None).await;
    let details_snapshot = frame(&mut source).await;
    assert!(details_snapshot.contains("event: task_snapshot"));
    let resume = event_id(&details_snapshot);
    append_steering_history(f, project, id, 2).await;
    let mut source = stream(&f.peer, &details_stream, &f.other, Some(resume)).await;
    let event = frame(&mut source).await;
    assert!(event.contains("event: task_event") && event.contains("\"command_id\""));
    assert!(!event.contains(PRIVATE_INSTRUCTION));
    let assignment = format!("{roles}/{}", developer.body["id"].as_str().unwrap());
    let role = send(
        &f.app,
        "PATCH",
        &assignment,
        &f.owner,
        Some(json!({"role":"viewer"})),
        &[("If-Match", developer.headers["etag"].to_str().unwrap())],
    )
    .await;
    assert_eq!(role.status, StatusCode::OK);
    assert_closed(&mut source).await;
    assert_viewer_access(f, item).await;
    let stream_path = format!("{item}/stream");
    revoke_project_access_closes_stream(
        f,
        &stream_path,
        &assignment,
        role.headers["etag"].to_str().unwrap(),
    )
    .await;
    let operator = send(
        &f.app,
        "POST",
        &roles,
        &f.owner,
        Some(json!({"organization_membership_id":member.body["id"],"role":"operator"})),
        &[("Idempotency-Key", "task-http-role-operator")],
    )
    .await;
    assert_eq!(operator.status, StatusCode::CREATED);
    let accessible = send(
        &f.peer,
        "GET",
        &format!("{item}/details"),
        &f.other,
        None,
        &[],
    )
    .await;
    assert_eq!(accessible.status, StatusCode::OK);
    stream_controls(f, &stream_path).await;
}

async fn assert_viewer_access(f: &Fixture, item: &str) {
    let operational = send(&f.peer, "GET", item, &f.other, None, &[]).await;
    assert_eq!(operational.status, StatusCode::OK);
    let protected = send(
        &f.peer,
        "GET",
        &format!("{item}/details"),
        &f.other,
        None,
        &[],
    )
    .await;
    assert_eq!(protected.status, StatusCode::FORBIDDEN);
    let denied = send(
        &f.peer,
        "POST",
        &format!("{item}/commands/cancel"),
        &f.other,
        Some(json!({"expected_state":"canceled"})),
        &[
            ("If-Match", operational.headers["etag"].to_str().unwrap()),
            ("Idempotency-Key", "task-http-viewer-denied-1"),
        ],
    )
    .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
}

async fn revoke_project_access_closes_stream(
    f: &Fixture,
    path: &str,
    assignment: &str,
    etag: &str,
) {
    let mut viewer = stream(&f.peer, path, &f.other, None).await;
    let snapshot = frame(&mut viewer).await;
    assert!(snapshot.contains("event: task_snapshot"));
    let position = event_id(&snapshot);

    let removed = send(
        &f.app,
        "DELETE",
        assignment,
        &f.owner,
        None,
        &[("If-Match", etag)],
    )
    .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
    assert_closed(&mut viewer).await;

    let reconnect = send(
        &f.peer,
        "GET",
        path,
        &f.other,
        None,
        &[("Last-Event-ID", position)],
    )
    .await;
    assert_eq!(reconnect.status, StatusCode::NOT_FOUND);
    assert_eq!(reconnect.body["error"]["code"], "not_found");
}

async fn stream_controls(f: &Fixture, path: &str) {
    let wrong_method = send(&f.app, "PUT", path, &f.owner, Some(json!({})), &[]).await;
    assert_eq!(wrong_method.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(wrong_method.body["error"]["code"], "method_not_allowed");
    logout_closes_stream(f, path).await;
    suspension_closes_streams(f, path).await;
    let mut operational = stream(&f.peer, path, &f.other, None).await;
    assert!(
        frame(&mut operational)
            .await
            .contains("event: task_snapshot")
    );
    let heartbeat = tokio::time::timeout(Duration::from_secs(20), operational.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&heartbeat).contains(": heartbeat"));
    f.peer_stop.send(true).unwrap();
    assert_closed(&mut operational).await;
    let user = format!("/api/v1/admin/users/{}", f.other_user);
    let mut live = stream(&f.app, path, &f.other, None).await;
    assert!(frame(&mut live).await.contains("event: task_snapshot"));
    let etag = admin_transition_tag(f, &user).await;
    suspend(f, &user, &etag).await;
    assert_closed(&mut live).await;
}

const ADMIN_REASON: (&str, &str) = ("X-Linex-Admin-Reason", "Synthetic stream suspension");

async fn admin_transition_tag(f: &Fixture, resource: &str) -> String {
    let response = send(&f.app, "GET", resource, &f.admin, None, &[ADMIN_REASON]).await;
    assert_eq!(response.status, StatusCode::OK);
    response.headers["etag"].to_str().unwrap().to_owned()
}

async fn suspend(f: &Fixture, resource: &str, etag: &str) -> String {
    let response = send(
        &f.app,
        "POST",
        &format!("{resource}/suspend"),
        &f.admin,
        Some(json!({})),
        &[ADMIN_REASON, ("If-Match", etag)],
    )
    .await;
    assert_eq!(response.status, StatusCode::OK, "{:?}", response.body);
    response.headers["etag"].to_str().unwrap().to_owned()
}

async fn suspension_closes_streams(f: &Fixture, path: &str) {
    let mut live = stream(&f.peer, path, &f.owner, None).await;
    assert!(frame(&mut live).await.contains("event: task_snapshot"));
    let organization = format!("/api/v1/admin/organizations/{}", f.org);
    let etag = admin_transition_tag(f, &organization).await;
    let suspended = suspend(f, &organization, &etag).await;
    assert_closed(&mut live).await;
    let response = send(
        &f.app,
        "POST",
        &format!("{organization}/reactivate"),
        &f.admin,
        Some(json!({})),
        &[ADMIN_REASON, ("If-Match", &suspended)],
    )
    .await;
    assert_eq!(response.status, StatusCode::OK, "{:?}", response.body);
}

async fn logout_closes_stream(f: &Fixture, path: &str) {
    let cookie = super::session(&f.p, f.owner_user, 0x68).await;
    let mut live = stream(&f.peer, path, &cookie, None).await;
    assert!(frame(&mut live).await.contains("event: task_snapshot"));
    let logout = send(
        &f.app,
        "POST",
        "/api/v1/auth/logout",
        &cookie,
        Some(json!({})),
        &[],
    )
    .await;
    assert_eq!(logout.status, StatusCode::NO_CONTENT);
    assert_closed(&mut live).await;
}

async fn append_steering_history(
    f: &Fixture,
    project: linex_domain::ProjectId,
    task: TaskId,
    count: usize,
) {
    let actor = AuthenticatedUserContext::from_authenticated_session(
        f.owner_user,
        CorrelationId::generate(),
    );
    let start = authorize_project::<StartTask>(f.p.as_ref(), actor, project)
        .await
        .unwrap();
    let viewer = authorize_project::<ViewProjectOperationalStatus>(f.p.as_ref(), actor, project)
        .await
        .unwrap();
    let mut revision = f.p.task_status(viewer, task).await.unwrap().revision;
    for _ in 0..count {
        f.p.record_command(
            start,
            CommandRecord {
                id: DomainEventId::generate(),
                task_id: task,
                expected_revision: revision,
                origin: WorkflowOrigin::Ui,
                kind: TaskCommandKind::Steer,
                source_id: format!("stream-fixture-{}", revision.get()),
                source_version: Some("stream-test".into()),
                delivery_id: None,
                provider_actor_id: None,
                fingerprint: [2; 32],
                head_sha: None,
                instruction: Some(PRIVATE_INSTRUCTION.into()),
            },
        )
        .await
        .unwrap();
        revision = linex_domain::Revision::new(revision.get() + 1).unwrap();
    }
}

pub(super) async fn stream(
    app: &Router,
    path: &str,
    cookie: &str,
    resume: Option<&str>,
) -> BodyDataStream {
    connect_stream(app, path, cookie, resume, &[]).await
}

async fn connect_stream(
    app: &Router,
    path: &str,
    cookie: &str,
    resume: Option<&str>,
    headers: &[(&str, &str)],
) -> BodyDataStream {
    let mut request = Request::builder().uri(path).header("Cookie", cookie);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    if let Some(resume) = resume {
        request = request.header("Last-Event-ID", resume);
    }
    let mut request = request.body(Body::empty()).unwrap();
    request.extensions_mut().insert(axum::extract::ConnectInfo(
        "127.0.0.1:43210".parse::<std::net::SocketAddr>().unwrap(),
    ));
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    response.into_body().into_data_stream()
}

pub(super) async fn assert_closed(stream: &mut BodyDataStream) {
    let next = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("bounded stream invalidation");
    assert!(next.is_none());
}

pub(super) async fn frame(stream: &mut BodyDataStream) -> String {
    let result = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .expect("bounded HTTP event stream")
        .unwrap()
        .unwrap();
    String::from_utf8(result.to_vec()).unwrap()
}
