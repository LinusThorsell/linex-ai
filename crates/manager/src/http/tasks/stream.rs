use std::{collections::VecDeque, convert::Infallible, sync::Arc, time::Duration};

use axum::{
    Extension, Router,
    extract::{Path, State, rejection::PathRejection},
    http::{HeaderMap, HeaderName, HeaderValue},
    response::{
        IntoResponse, Response,
        sse::{Event, Sse},
    },
    routing::get,
};
use linex_application::{
    PlatformScope, SessionVerifierHash, ViewProjectOperationalStatus,
    workflow::queries::{TaskBrowserSession, TaskPageSize, TimelineQuery, ViewerTask},
};
use linex_domain::{
    AdministrativeReason, CorrelationId, ErrorCode, OrganizationId, Revision, TaskId,
};
use serde::Serialize;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

use super::{
    ApiError, ApiErrorEnvelope, AuthState, AuthenticatedBrowser, availability_error, dto, internal,
    path, task_grant, workflow_error,
};
use crate::http::browser_session::session_verifier;
use crate::http::{
    conditional::parse_reason,
    organizations::{admin_context, conditional_error},
};

const POLL: Duration = Duration::from_secs(1);
const DATABASE_DEADLINE: Duration = Duration::from_secs(2);
const HEARTBEAT: Duration = Duration::from_secs(15);
const REPLAY_CAP: i64 = 1_000;
const REPLAY_PAGE: u16 = 32;
const LAST_EVENT_ID: HeaderName = HeaderName::from_static("last-event-id");

#[derive(Serialize, utoipa::ToSchema)]
pub struct TaskResync {
    reason: &'static str,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(untagged)]
pub enum TaskStreamData {
    Snapshot(dto::TaskResponse),
    Event(dto::TaskEventResponse),
    Resync(TaskResync),
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(untagged)]
pub enum DeveloperTaskStreamData {
    Snapshot(dto::TaskResponse),
    Event(dto::DeveloperTaskEventResponse),
    Resync(TaskResync),
}

pub(super) fn routes() -> Router<AuthState> {
    Router::new()
        .route(
            "/organizations/{organization_id}/tasks/{task_id}/stream",
            get(viewer).fallback(super::method_not_allowed),
        )
        .route(
            "/organizations/{organization_id}/tasks/{task_id}/details/stream",
            get(developer).fallback(super::method_not_allowed),
        )
        .route(
            "/admin/organizations/{organization_id}/tasks/{task_id}/stream",
            get(administrator).fallback(super::method_not_allowed),
        )
}

#[derive(Clone)]
pub(super) struct StreamControl {
    pub permits: Arc<Semaphore>,
    pub shutdown: Option<watch::Receiver<bool>>,
}

impl Default for StreamControl {
    fn default() -> Self {
        Self {
            permits: Arc::new(Semaphore::new(100)),
            shutdown: None,
        }
    }
}

#[derive(Clone)]
enum Audience {
    Operational,
    Developer,
    Administrator(AdministrativeReason),
}

impl Audience {
    fn name(&self) -> &'static str {
        match self {
            Self::Operational => "operational",
            Self::Developer => "developer",
            Self::Administrator(_) => "administrator",
        }
    }
}

#[derive(Clone)]
struct StreamRequest {
    state: AuthState,
    browser: AuthenticatedBrowser,
    verifier: SessionVerifierHash,
    request: CorrelationId,
    org: OrganizationId,
    task: TaskId,
    audience: Audience,
}

impl StreamRequest {
    fn binding(&self) -> impl Serialize + use<> {
        (
            "task-replay",
            self.org,
            self.task,
            self.audience.name(),
            "revision_asc",
        )
    }

    async fn snapshot(&self) -> Result<(ViewerTask, i64), ApiError> {
        let session = TaskBrowserSession {
            id: self.browser.0.id,
            verifier: self.verifier,
        };
        let api = super::api(&self.state, self.request)?;
        match &self.audience {
            Audience::Operational => {
                let grant = task_grant::<ViewProjectOperationalStatus>(
                    &self.state,
                    &self.browser,
                    self.request,
                    self.org,
                    self.task,
                )
                .await?;
                let snapshot = api
                    .queries
                    .viewer_stream_snapshot(grant, self.task, session)
                    .await
                    .map_err(|error| workflow_error(error, self.request))?;
                Ok((snapshot.task, snapshot.authorization_generation))
            }
            Audience::Developer => {
                let grant = task_grant(
                    &self.state,
                    &self.browser,
                    self.request,
                    self.org,
                    self.task,
                )
                .await?;
                let snapshot = api
                    .queries
                    .developer_stream_snapshot(grant, self.task, session)
                    .await
                    .map_err(|error| workflow_error(error, self.request))?;
                Ok((snapshot.task, snapshot.authorization_generation))
            }
            Audience::Administrator(reason) => {
                let admin = admin_context(
                    &self.state,
                    &self.browser,
                    self.request,
                    PlatformScope::Organization(self.org),
                )
                .await?;
                let snapshot = api
                    .platform_queries
                    .stream_snapshot_as_admin(admin, reason.clone(), self.task, session)
                    .await
                    .map_err(|error| workflow_error(error, self.request))?;
                Ok((snapshot.task, snapshot.authorization_generation))
            }
        }
    }

    async fn catch_up(&self, after: Revision) -> Result<VecDeque<RecordedFrame>, ApiError> {
        let api = super::api(&self.state, self.request)?;
        let query = TimelineQuery {
            after: Some(after),
            size: TaskPageSize::new(REPLAY_PAGE).expect("bounded replay page"),
        };
        match &self.audience {
            Audience::Operational => {
                let grant = task_grant(
                    &self.state,
                    &self.browser,
                    self.request,
                    self.org,
                    self.task,
                )
                .await?;
                let page = api
                    .queries
                    .viewer_timeline(grant, self.task, query)
                    .await
                    .map_err(|error| workflow_error(error, self.request))?;
                page.items
                    .into_iter()
                    .map(|row| {
                        let revision = row.revision;
                        self.frame("task_event", revision, &dto::TaskEventResponse::from(row))
                    })
                    .collect()
            }
            Audience::Developer => {
                let grant = task_grant(
                    &self.state,
                    &self.browser,
                    self.request,
                    self.org,
                    self.task,
                )
                .await?;
                let page = api
                    .queries
                    .developer_timeline(grant, self.task, query)
                    .await
                    .map_err(|error| workflow_error(error, self.request))?;
                page.items
                    .into_iter()
                    .map(|row| {
                        let revision = row.operational.revision;
                        self.frame(
                            "task_event",
                            revision,
                            &dto::DeveloperTaskEventResponse::from(row),
                        )
                    })
                    .collect()
            }
            Audience::Administrator(reason) => {
                let admin = admin_context(
                    &self.state,
                    &self.browser,
                    self.request,
                    PlatformScope::Organization(self.org),
                )
                .await?;
                let page = api
                    .platform_queries
                    .timeline_as_admin(admin, reason.clone(), self.task, query)
                    .await
                    .map_err(|error| workflow_error(error, self.request))?;
                page.items
                    .into_iter()
                    .map(|row| {
                        let revision = row.operational.revision;
                        self.frame(
                            "task_event",
                            revision,
                            &dto::DeveloperTaskEventResponse::from(row),
                        )
                    })
                    .collect()
            }
        }
    }

    fn frame(
        &self,
        name: &'static str,
        revision: Revision,
        payload: &impl Serialize,
    ) -> Result<RecordedFrame, ApiError> {
        let api = super::api(&self.state, self.request)?;
        let token = api
            .keys
            .encode(&self.binding(), revision.get())
            .map_err(|()| internal(self.request))?;
        let event = Event::default()
            .event(name)
            .id(token)
            .json_data(payload)
            .map_err(|_| internal(self.request))?;
        Ok(RecordedFrame { event, revision })
    }

    fn resume(&self, headers: &HeaderMap, current: Revision) -> Result<Option<Revision>, ()> {
        let mut values = headers.get_all(&LAST_EVENT_ID).iter();
        let Some(value) = values.next() else {
            return Ok(None);
        };
        if values.next().is_some() {
            return Err(());
        }
        let api = self.state.tasks.as_ref().ok_or(())?;
        let revision: i64 = api
            .keys
            .decode(&self.binding(), value.to_str().map_err(|_| ())?)?;
        let watermark = current.get();
        if revision > watermark || revision <= 0 || watermark - revision > REPLAY_CAP {
            return Err(());
        }
        Revision::new(revision).map(Some).map_err(|_| ())
    }
}

struct RecordedFrame {
    event: Event,
    revision: Revision,
}

struct LiveStream {
    request: StreamRequest,
    generation: i64,
    initial: Option<RecordedFrame>,
    position: Revision,
    snapshot: Option<ViewerTask>,
    queued: VecDeque<RecordedFrame>,
    shutdown: Option<watch::Receiver<bool>>,
    last_delivery: tokio::time::Instant,
    _permit: OwnedSemaphorePermit,
}

enum Delivery {
    Frame(Event),
    Resync,
}

impl LiveStream {
    fn stopping(&self) -> bool {
        self.shutdown.as_ref().is_some_and(|stop| *stop.borrow())
    }

    async fn rechecked_snapshot(&self) -> Option<ViewerTask> {
        let (task, generation) = self.request.snapshot().await.ok()?;
        (generation == self.generation).then_some(task)
    }

    async fn next(&mut self) -> Option<Delivery> {
        if self.stopping() {
            return None;
        }
        loop {
            let current = tokio::time::timeout(DATABASE_DEADLINE, self.rechecked_snapshot())
                .await
                .ok()??;
            if self.stopping() {
                return None;
            }
            let current_revision = current.status.revision;
            if current_revision.get() - self.position.get() > REPLAY_CAP {
                return Some(Delivery::Resync);
            }
            if let Some(initial) = self.initial.take() {
                self.last_delivery = tokio::time::Instant::now();
                return Some(Delivery::Frame(initial.event));
            }
            if let Some(frame) = self.queued.pop_front() {
                if self.position.get().checked_add(1) != Some(frame.revision.get()) {
                    return Some(Delivery::Resync);
                }
                self.position = frame.revision;
                self.last_delivery = tokio::time::Instant::now();
                return Some(Delivery::Frame(frame.event));
            }
            if current_revision != self.position {
                self.queued =
                    tokio::time::timeout(DATABASE_DEADLINE, self.request.catch_up(self.position))
                        .await
                        .ok()?
                        .ok()?;
                if self.queued.is_empty() {
                    return Some(Delivery::Resync);
                }
                continue;
            }
            if self.snapshot.as_ref() != Some(&current) {
                let response = dto::TaskResponse::from(current.clone());
                let frame = self
                    .request
                    .frame("task_snapshot", self.position, &response)
                    .ok()?;
                self.snapshot = Some(current);
                self.last_delivery = tokio::time::Instant::now();
                return Some(Delivery::Frame(frame.event));
            }
            if self.last_delivery.elapsed() >= HEARTBEAT {
                self.last_delivery = tokio::time::Instant::now();
                return Some(Delivery::Frame(Event::default().comment("heartbeat")));
            }
            wait(&mut self.shutdown).await?;
        }
    }
}

#[utoipa::path(get, path = "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/stream", tag = "tasks", operation_id = "stream_admin_task_events",
    params(("organization_id" = String, Path), ("task_id" = String, Path), ("Last-Event-ID" = Option<String>, Header), ("X-Linex-Admin-Reason" = String, Header)),
    responses((status = 200, content_type = "text/event-stream", body = DeveloperTaskStreamData),
        (status = 400, body = ApiErrorEnvelope), (status = 401, body = ApiErrorEnvelope),
        (status = 403, body = ApiErrorEnvelope), (status = 404, body = ApiErrorEnvelope),
        (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn administrator(
    State(state): State<AuthState>,
    Extension(request): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    target: Result<Path<(OrganizationId, TaskId)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let reason = parse_reason(&headers).map_err(|error| conditional_error(error, request))?;
    authorize_connection(
        state,
        browser,
        request,
        target,
        &headers,
        Audience::Administrator(reason),
    )
    .await
}

async fn wait(shutdown: &mut Option<watch::Receiver<bool>>) -> Option<()> {
    if let Some(stop) = shutdown {
        if *stop.borrow() {
            return None;
        }
        tokio::select! {
            () = tokio::time::sleep(POLL) => Some(()),
            _ = stop.changed() => None,
        }
    } else {
        tokio::time::sleep(POLL).await;
        Some(())
    }
}

fn sse(
    stream: impl futures_util::Stream<Item = Result<Event, Infallible>> + Send + 'static,
) -> Response {
    let mut response = Sse::new(stream).into_response();
    response.headers_mut().insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    response
}

fn resync() -> Event {
    Event::default()
        .event("resync")
        .id("")
        .json_data(TaskResync {
            reason: "position_unavailable",
        })
        .expect("the static resync payload is serializable")
}

async fn connect(request: StreamRequest, headers: &HeaderMap) -> Result<Response, ApiError> {
    let api = super::api(&request.state, request.request)?;
    let permit = api
        .streams
        .permits
        .clone()
        .try_acquire_owned()
        .map_err(|_| availability_error(request.request))?;
    let shutdown = api.streams.shutdown.clone();
    let (snapshot, generation) = tokio::time::timeout(DATABASE_DEADLINE, request.snapshot())
        .await
        .map_err(|_| availability_error(request.request))??;
    let current = snapshot.status.revision;
    let (initial, position, previous) = match request.resume(headers, current) {
        Ok(None) => {
            let response = dto::TaskResponse::from(snapshot.clone());
            let initial = request.frame("task_snapshot", current, &response)?;
            (Some(initial), current, Some(snapshot))
        }
        Ok(Some(position)) => (None, position, None),
        Err(()) => return Ok(sse(futures_util::stream::once(async { Ok(resync()) }))),
    };
    let stream = LiveStream {
        request,
        generation,
        initial,
        position,
        snapshot: previous,
        queued: VecDeque::new(),
        shutdown,
        last_delivery: tokio::time::Instant::now(),
        _permit: permit,
    };
    Ok(sse(futures_util::stream::unfold(
        Some(stream),
        |state| async move {
            let mut state = state?;
            match state.next().await? {
                Delivery::Frame(event) => Some((Ok(event), Some(state))),
                Delivery::Resync => Some((Ok(resync()), None)),
            }
        },
    )))
}

async fn authorize_connection(
    state: AuthState,
    browser: AuthenticatedBrowser,
    request: CorrelationId,
    target: Result<Path<(OrganizationId, TaskId)>, PathRejection>,
    headers: &HeaderMap,
    audience: Audience,
) -> Result<Response, ApiError> {
    let (org, task) = path(target, request)?;
    let verifier = session_verifier(&state, headers)
        .map_err(|_| ApiError::new(ErrorCode::AuthenticationRequired, request))?;
    connect(
        StreamRequest {
            state,
            browser,
            verifier,
            request,
            org,
            task,
            audience,
        },
        headers,
    )
    .await
}

#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}/tasks/{task_id}/stream", tag = "tasks", operation_id = "stream_task_events",
    params(("organization_id" = String, Path), ("task_id" = String, Path), ("Last-Event-ID" = Option<String>, Header)),
    responses((status = 200, content_type = "text/event-stream", body = TaskStreamData),
        (status = 401, body = ApiErrorEnvelope), (status = 403, body = ApiErrorEnvelope),
        (status = 404, body = ApiErrorEnvelope), (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn viewer(
    State(state): State<AuthState>,
    Extension(request): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    target: Result<Path<(OrganizationId, TaskId)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    authorize_connection(
        state,
        browser,
        request,
        target,
        &headers,
        Audience::Operational,
    )
    .await
}

#[utoipa::path(get, path = "/api/v1/organizations/{organization_id}/tasks/{task_id}/details/stream", tag = "tasks", operation_id = "stream_developer_task_events",
    params(("organization_id" = String, Path), ("task_id" = String, Path), ("Last-Event-ID" = Option<String>, Header)),
    responses((status = 200, content_type = "text/event-stream", body = DeveloperTaskStreamData),
        (status = 401, body = ApiErrorEnvelope), (status = 403, body = ApiErrorEnvelope),
        (status = 404, body = ApiErrorEnvelope), (status = 503, body = ApiErrorEnvelope)))]
pub(crate) async fn developer(
    State(state): State<AuthState>,
    Extension(request): Extension<CorrelationId>,
    Extension(browser): Extension<AuthenticatedBrowser>,
    target: Result<Path<(OrganizationId, TaskId)>, PathRejection>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    authorize_connection(
        state,
        browser,
        request,
        target,
        &headers,
        Audience::Developer,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use linex_application::workflow::{
        TaskStatus, outbox::DeliveryDisposition, queries::TaskSyncHealth,
    };
    use linex_domain::{
        ProjectId, UtcTimestamp,
        workflow::{SchedulingStatus, TaskLifecycle, TaskScheduling},
    };

    #[test]
    fn completed_task_keeps_its_state_in_rest_and_stream_snapshots() {
        let at = UtcTimestamp::from_unix_timestamp_micros(1_700_000_000_000_000).unwrap();
        let status = TaskStatus {
            id: TaskId::generate(),
            project_id: ProjectId::generate(),
            lifecycle: TaskLifecycle::Completed,
            scheduling: TaskScheduling {
                status: SchedulingStatus::NotApplicable,
                reason: None,
                until: None,
            },
            revision: Revision::new(8).unwrap(),
            created_at: at,
        };
        for (disposition, diagnostic, expected) in [
            (DeliveryDisposition::Pending, None, "sync_pending"),
            (
                DeliveryDisposition::Uncertain,
                Some("uncertain"),
                "sync_pending",
            ),
            (
                DeliveryDisposition::DeadLetter,
                Some("unsupported"),
                "sync_failed",
            ),
        ] {
            let task = ViewerTask {
                status,
                work_item_id: "synthetic-completed-item".into(),
                title: None,
                priority: None,
                updated_at: at,
                sync: Some(TaskSyncHealth {
                    status: disposition.sync_health(),
                    disposition,
                    diagnostic_code: diagnostic.map(str::to_owned),
                }),
            };
            let rest = serde_json::to_value(dto::TaskResponse::from(task.clone())).unwrap();
            let payload = TaskStreamData::Snapshot(dto::TaskResponse::from(task));
            let event = serde_json::to_value(payload).unwrap();
            assert_eq!(rest, event);
            assert_eq!(event["lifecycle_state"], "completed");
            assert_eq!(
                event["plane_sync"],
                serde_json::json!({
                    "status": expected, "disposition": disposition.as_str(), "diagnostic_code": diagnostic,
                })
            );
        }
    }
}
