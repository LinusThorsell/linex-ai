use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::{
    BoxFuture, TenantContext,
    connections::{
        DiscoveredProject,
        limiter::{RatePolicy, RequestPriority},
        valid_workspace,
    },
    ports::providers::{
        CommentRequest, Continuation, EffectCertainty, EffectReceipt, ExternalId, FailureKind,
        Observation, ObservationIdentity, Operation, PageRequest, ProviderFailure, ProviderKind,
        ProviderMetadata, ProviderPage, ProviderResult, RateObservation, Resource, ResourceScope,
        TicketDiscoveryProvider, TicketProvider, TicketRequestAccess, TicketRequestPermit,
        UntrustedText, VersionLabel, WorkItem, WorkItemState,
    },
};
use linex_domain::{ProviderEffectId, UtcTimestamp};
use reqwest::{
    Client, StatusCode,
    header::{ACCEPT, HeaderValue},
};
use ring::hmac;
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
use url::Url;
use zeroize::Zeroizing;

const ORIGIN: &str = "https://api.plane.so/";
const MAX_BYTES: usize = 1_048_576;
const MAX_PAGES: u32 = 20;
// Availability bound only; PostgreSQL remains the shared budget authority.
static REQUEST_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(32);

#[derive(Clone)]
pub struct PlaneAdapter {
    client: Client,
    access: Arc<dyn TicketRequestAccess>,
}
impl PlaneAdapter {
    /// # Errors
    /// Returns only a safe category if the restricted HTTP client cannot be built.
    pub fn new(access: Arc<dyn TicketRequestAccess>) -> Result<Self, ProviderFailure> {
        let client = Self::client_builder().build().map_err(|_| {
            failure(
                Operation::TicketProjects,
                FailureKind::Permanent,
                RateObservation::default(),
            )
        })?;
        Ok(Self { client, access })
    }

    fn client_builder() -> reqwest::ClientBuilder {
        Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .pool_max_idle_per_host(2)
    }
    /// Plane's documented default, deliberately outside domain policy.
    /// # Panics
    /// Only if the compile-time provider policy violates its own bounds.
    #[must_use]
    pub fn default_rate_policy() -> RatePolicy {
        RatePolicy::new(60, 3, 60).expect("constant bounded Plane policy")
    }

    /// # Errors
    /// Rejects a reserve outside the provider's finite request budget.
    pub fn rate_policy(reserve: u32) -> Result<RatePolicy, linex_application::TenancyFailure> {
        RatePolicy::new(60, reserve, 60)
    }

    async fn page<T: for<'de> Deserialize<'de>>(
        &self,
        context: TenantContext,
        scope: &ResourceScope,
        path: &str,
        page: PageRequest,
        op: Operation,
    ) -> ProviderResult<ProviderPage<T>> {
        validate_scope(scope, op)?;
        if context.organization_id() != scope.organization_id {
            return Err(failure(op, FailureKind::Denied, RateObservation::default()));
        }
        // Authorize before reading a cursor; a cursor never conveys authority.
        let permit = self
            .access
            .authorize(context, scope, RequestPriority::Routine)
            .await?;
        self.page_with_permit(context, scope, path, page, op, permit)
            .await
    }

    async fn page_with_permit<T: for<'de> Deserialize<'de>>(
        &self,
        context: TenantContext,
        scope: &ResourceScope,
        path: &str,
        page: PageRequest,
        op: Operation,
        permit: TicketRequestPermit,
    ) -> ProviderResult<ProviderPage<T>> {
        let cursor_key = Zeroizing::new(
            hmac::sign(
                &hmac::Key::new(hmac::HMAC_SHA256, permit.credential.expose()),
                &permit.continuation_binding,
            )
            .as_ref()
            .to_vec(),
        );
        let number = decode_cursor(
            page.continuation.as_ref(),
            scope,
            path,
            page.limit.get(),
            &cursor_key,
            op,
        )?;
        let mut query = vec![
            ("per_page", page.limit.get().to_string()),
            ("order_by", "id".to_owned()),
        ];
        if op == Operation::TicketList {
            query.push(("expand", "state".to_owned()));
        }
        if number > 0 {
            query.push(("cursor", format!("{}:{number}:0", page.limit.get())));
        }
        let observation = self
            .send_permit(context, scope, path, &query, op, permit)
            .await?;
        let payload: PagePayload<T> = serde_json::from_value(observation.value).map_err(|_| {
            failure(
                op,
                FailureKind::InvalidData,
                observation.metadata.rate.clone(),
            )
        })?;
        if payload.results.len() > page.limit.get()
            || payload.count != payload.results.len()
            || (payload.next_page_results && payload.results.is_empty())
        {
            return Err(failure(
                op,
                FailureKind::InvalidData,
                observation.metadata.rate,
            ));
        }
        let next = if payload.next_page_results {
            let expected = format!("{}:{}:0", page.limit.get(), number + 1);
            if payload.next_cursor.as_deref() != Some(expected.as_str()) || number + 1 >= MAX_PAGES
            {
                return Err(failure(
                    op,
                    FailureKind::InvalidData,
                    observation.metadata.rate,
                ));
            }
            Some(encode_cursor(
                scope,
                path,
                page.limit.get(),
                number + 1,
                &cursor_key,
                op,
            )?)
        } else {
            None
        };
        Ok(Observation {
            value: ProviderPage {
                items: payload.results,
                next,
            },
            metadata: observation.metadata,
        })
    }

    async fn send_permit(
        &self,
        context: TenantContext,
        scope: &ResourceScope,
        path: &str,
        query: &[(&str, String)],
        op: Operation,
        permit: TicketRequestPermit,
    ) -> ProviderResult<serde_json::Value> {
        self.request_permit(
            context,
            scope,
            PlaneRequest {
                path,
                query,
                operation: op,
                body: None,
            },
            permit,
        )
        .await
    }

    async fn request_permit(
        &self,
        context: TenantContext,
        scope: &ResourceScope,
        request: PlaneRequest<'_>,
        permit: TicketRequestPermit,
    ) -> ProviderResult<serde_json::Value> {
        let PlaneRequest {
            path,
            query,
            operation: op,
            body,
        } = request;
        let _slot = tokio::time::timeout(Duration::from_secs(1), REQUEST_SLOTS.acquire())
            .await
            .map_err(|_| failure(op, FailureKind::Transient, RateObservation::default()))?
            .map_err(|_| failure(op, FailureKind::Transient, RateObservation::default()))?;
        self.access.recheck(context, scope).await?;
        let request = self.build_request(path, query, op, &permit.credential, body)?;
        let response = request.send().await.map_err(|_| {
            request_failure(
                op,
                FailureKind::Transient,
                RateObservation::default(),
                body.is_some(),
            )
        })?;
        let rate = parse_rate(response.headers());
        let request_id = response
            .headers()
            .get("x-request-id")
            .and_then(|v| v.to_str().ok())
            .filter(|v| {
                !v.as_bytes()
                    .windows(permit.credential.expose().len().max(1))
                    .any(|part| part == permit.credential.expose())
            })
            .and_then(|v| ExternalId::new(v).ok());
        self.access
            .observe(
                permit.reservation,
                rate.clone(),
                response.status() == StatusCode::TOO_MANY_REQUESTS,
            )
            .await
            .map_err(|mut error| {
                if body.is_some() {
                    error.certainty = EffectCertainty::Unknown;
                }
                error
            })?;
        let kind = match response.status().as_u16() {
            200 | 201 => None,
            401 | 403 => Some(FailureKind::Denied),
            404 => Some(FailureKind::Missing),
            429 => Some(FailureKind::Throttled),
            409 => Some(FailureKind::Conflict),
            402 | 405 | 501 => Some(FailureKind::Unsupported),
            500..=599 => Some(FailureKind::Transient),
            _ => Some(FailureKind::Permanent),
        };
        if let Some(kind) = kind {
            return Err(request_failure(
                op,
                kind,
                rate,
                body.is_some() && kind == FailureKind::Transient,
            ));
        }
        let is_effect = body.is_some();
        let value =
            decode_response(response, op, rate.clone(), &permit.credential, is_effect).await?;
        let mut metadata = metadata(op, rate);
        metadata.request_id = request_id;
        self.access
            .recheck(context, scope)
            .await
            .map_err(|mut error| {
                if is_effect {
                    error.certainty = EffectCertainty::Unknown;
                }
                error
            })?;
        Ok(Observation { value, metadata })
    }
    fn build_request(
        &self,
        path: &str,
        query: &[(&str, String)],
        op: Operation,
        credential: &linex_application::ProtocolSecret,
        body: Option<&serde_json::Value>,
    ) -> Result<reqwest::RequestBuilder, ProviderFailure> {
        // Path is constructed exclusively from individually validated identifiers.
        let mut key = HeaderValue::from_bytes(credential.expose())
            .map_err(|_| failure(op, FailureKind::InvalidInput, RateObservation::default()))?;
        key.set_sensitive(true);
        let mut url = Url::parse(ORIGIN)
            .and_then(|u| u.join(path))
            .map_err(|_| failure(op, FailureKind::InvalidInput, RateObservation::default()))?;
        url.query_pairs_mut()
            .extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
        if url.origin() != Url::parse(ORIGIN).expect("fixed origin").origin()
            || !path.starts_with("api/v1/workspaces/")
        {
            return Err(failure(
                op,
                FailureKind::InvalidInput,
                RateObservation::default(),
            ));
        }
        let request = if let Some(body) = body {
            let bytes = serde_json::to_vec(body)
                .map_err(|_| failure(op, FailureKind::InvalidInput, RateObservation::default()))?;
            self.client
                .post(url)
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(bytes)
        } else {
            self.client.get(url)
        };
        Ok(request
            .header("X-API-Key", key)
            .header(ACCEPT, "application/json"))
    }
}

struct PlaneRequest<'a> {
    path: &'a str,
    query: &'a [(&'a str, String)],
    operation: Operation,
    body: Option<&'a serde_json::Value>,
}
async fn decode_response(
    mut response: reqwest::Response,
    op: Operation,
    rate: RateObservation,
    credential: &linex_application::ProtocolSecret,
    is_effect: bool,
) -> Result<serde_json::Value, ProviderFailure> {
    if response
        .content_length()
        .is_some_and(|size| size > MAX_BYTES as u64)
    {
        return Err(request_failure(
            op,
            FailureKind::InvalidData,
            rate,
            is_effect,
        ));
    }
    let mut body = Zeroizing::new(Vec::new());
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| request_failure(op, FailureKind::Transient, rate.clone(), is_effect))?
    {
        if chunk.len() > MAX_BYTES - body.len() {
            return Err(request_failure(
                op,
                FailureKind::InvalidData,
                rate,
                is_effect,
            ));
        }
        body.extend_from_slice(&chunk);
    }
    if !credential.expose().is_empty()
        && body
            .windows(credential.expose().len())
            .any(|value| value == credential.expose())
    {
        return Err(request_failure(
            op,
            FailureKind::InvalidData,
            rate,
            is_effect,
        ));
    }
    let value = serde_json::from_slice(&body)
        .map_err(|_| request_failure(op, FailureKind::InvalidData, rate.clone(), is_effect))?;
    if credential
        .expose_text()
        .is_ok_and(|secret| contains_secret(&value, secret))
    {
        return Err(request_failure(
            op,
            FailureKind::InvalidData,
            rate,
            is_effect,
        ));
    }
    Ok(value)
}

fn contains_secret(value: &serde_json::Value, secret: &str) -> bool {
    match value {
        serde_json::Value::String(text) => text.contains(secret),
        serde_json::Value::Array(values) => values.iter().any(|v| contains_secret(v, secret)),
        serde_json::Value::Object(values) => values
            .iter()
            .any(|(key, value)| key.contains(secret) || contains_secret(value, secret)),
        _ => false,
    }
}

#[cfg(test)]
#[path = "../tests/support/protocol.rs"]
mod protocol_tests;

#[derive(Deserialize)]
struct PagePayload<T> {
    results: Vec<T>,
    count: usize,
    next_page_results: bool,
    next_cursor: Option<String>,
}
#[derive(Deserialize)]
struct ProjectDto {
    id: String,
    name: String,
}

impl TicketDiscoveryProvider for PlaneAdapter {
    fn list_projects<'a>(
        &'a self,
        context: TenantContext,
        workspace: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<DiscoveredProject>>> {
        Box::pin(async move {
            let path = format!(
                "api/v1/workspaces/{}/projects/",
                workspace.namespace.as_str()
            );
            let response = self
                .page::<ProjectDto>(context, workspace, &path, page, Operation::TicketProjects)
                .await?;
            let items = response
                .value
                .items
                .into_iter()
                .map(|p| {
                    validate_uuid(&p.id, Operation::TicketProjects)?;
                    if p.name.is_empty()
                        || p.name.len() > 128
                        || p.name.chars().any(char::is_control)
                    {
                        return Err(failure(
                            Operation::TicketProjects,
                            FailureKind::InvalidData,
                            RateObservation::default(),
                        ));
                    }
                    Ok(DiscoveredProject {
                        id: p.id,
                        name: p.name,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Observation {
                value: ProviderPage {
                    items,
                    next: response.value.next,
                },
                metadata: response.metadata,
            })
        })
    }
}

impl TicketProvider for PlaneAdapter {
    fn list_work_items<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<WorkItem>>> {
        Box::pin(async move {
            let (workspace, project) = split_project_scope(scope, Operation::TicketList)?;
            let path = format!("api/v1/workspaces/{workspace}/projects/{project}/work-items/");
            let response = self
                .page::<WorkItemDto>(context, scope, &path, page, Operation::TicketList)
                .await?;
            let items = response
                .value
                .items
                .into_iter()
                .map(|item| normalize_item(item, scope))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Observation {
                value: ProviderPage {
                    items,
                    next: response.value.next,
                },
                metadata: response.metadata,
            })
        })
    }
    fn read_work_item<'a>(
        &'a self,
        context: TenantContext,
        resource: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<WorkItem>> {
        Box::pin(async move {
            let (workspace, project) = split_project_scope(&resource.scope, Operation::TicketRead)?;
            validate_uuid(resource.id.as_str(), Operation::TicketRead)?;
            let path = format!(
                "api/v1/workspaces/{workspace}/projects/{project}/work-items/{}/",
                resource.id.as_str()
            );
            if context.organization_id() != resource.scope.organization_id {
                return Err(failure(
                    Operation::TicketRead,
                    FailureKind::Denied,
                    RateObservation::default(),
                ));
            }
            let permit = self
                .access
                .authorize(context, &resource.scope, RequestPriority::Routine)
                .await?;
            let response = self
                .send_permit(
                    context,
                    &resource.scope,
                    &path,
                    &[("expand", "state".to_owned())],
                    Operation::TicketRead,
                    permit,
                )
                .await?;
            let item = serde_json::from_value(response.value).map_err(|_| {
                failure(
                    Operation::TicketRead,
                    FailureKind::InvalidData,
                    response.metadata.rate.clone(),
                )
            })?;
            let value = normalize_item(item, &resource.scope)?;
            if value.resource != *resource {
                return Err(failure(
                    Operation::TicketRead,
                    FailureKind::InvalidData,
                    response.metadata.rate,
                ));
            }
            Ok(Observation {
                value,
                metadata: response.metadata,
            })
        })
    }
    fn post_comment(
        &self,
        _: TenantContext,
        _: CommentRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        Box::pin(async {
            Err(failure(
                Operation::TicketComment,
                FailureKind::Unsupported,
                RateObservation::default(),
            ))
        })
    }
    fn observe_comment<'a>(
        &'a self,
        _: TenantContext,
        _: &'a Resource,
        _: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        Box::pin(async {
            Err(failure(
                Operation::TicketCommentRead,
                FailureKind::Unsupported,
                RateObservation::default(),
            ))
        })
    }
}

#[derive(Deserialize)]
struct WorkItemDto {
    id: String,
    project: String,
    name: String,
    description_html: Option<String>,
    state: StateDto,
    assignees: Vec<String>,
    labels: Vec<String>,
    updated_at: Option<String>,
    priority: Option<String>,
    created_by: Option<String>,
}
#[derive(Deserialize)]
struct StateDto {
    group: String,
}
fn normalize_item(item: WorkItemDto, scope: &ResourceScope) -> Result<WorkItem, ProviderFailure> {
    use linex_application::workflow::queries::{TicketListMetadata, TicketPriority};

    let op = Operation::TicketRead;
    validate_uuid(&item.id, op)?;
    let (_, project) = split_project_scope(scope, op)?;
    if item.project != project || item.assignees.len() > 100 || item.labels.len() > 100 {
        return Err(failure(
            op,
            FailureKind::InvalidData,
            RateObservation::default(),
        ));
    }
    let invalid = || failure(op, FailureKind::InvalidData, RateObservation::default());
    let ids = |values: Vec<String>| {
        values
            .into_iter()
            .map(|v| {
                validate_uuid(&v, op)?;
                ExternalId::new(v).map_err(|_| invalid())
            })
            .collect::<Result<Vec<_>, _>>()
    };
    Ok(WorkItem {
        resource: Resource {
            scope: scope.clone(),
            id: ExternalId::new(item.id).map_err(|_| invalid())?,
        },
        title: UntrustedText::new(item.name).map_err(|_| invalid())?,
        list_metadata: TicketListMetadata {
            priority: match item.priority.as_deref() {
                Some("urgent") => Some(TicketPriority::Urgent),
                Some("high") => Some(TicketPriority::High),
                Some("medium") => Some(TicketPriority::Medium),
                Some("low") => Some(TicketPriority::Low),
                Some("none") => Some(TicketPriority::None),
                _ => None,
            },
            author: item
                .created_by
                .filter(|id| validate_uuid(id, op).is_ok())
                .and_then(|id| ExternalId::new(id).ok()),
        },
        description: item
            .description_html
            .filter(|s| !s.is_empty())
            .map(UntrustedText::new)
            .transpose()
            .map_err(|_| invalid())?,
        state: match item.state.group.as_str() {
            "completed" => WorkItemState::Completed,
            "cancelled" => WorkItemState::Canceled,
            "backlog" | "unstarted" | "started" => WorkItemState::Open,
            _ => return Err(invalid()),
        },
        assignees: ids(item.assignees)?,
        labels: ids(item.labels)?,
        observation: ObservationIdentity {
            delivery_id: None,
            resource_version: None,
            provider_updated_at: item
                .updated_at
                .map(|v| v.parse().map_err(|_| invalid()))
                .transpose()?,
        },
    })
}

fn validate_scope(scope: &ResourceScope, op: Operation) -> Result<(), ProviderFailure> {
    let workspace = if matches!(op, Operation::TicketProjects) {
        scope.namespace.as_str()
    } else {
        split_project_scope(scope, op)?.0
    };
    if !valid_workspace(workspace) {
        return Err(failure(
            op,
            FailureKind::InvalidInput,
            RateObservation::default(),
        ));
    }
    Ok(())
}
fn split_project_scope(
    scope: &ResourceScope,
    op: Operation,
) -> Result<(&str, &str), ProviderFailure> {
    let (workspace, project) = scope
        .namespace
        .as_str()
        .split_once('/')
        .ok_or_else(|| failure(op, FailureKind::InvalidInput, RateObservation::default()))?;
    if !valid_workspace(workspace) {
        return Err(failure(
            op,
            FailureKind::InvalidInput,
            RateObservation::default(),
        ));
    }
    validate_uuid(project, op)?;
    Ok((workspace, project))
}
fn validate_uuid(value: &str, op: Operation) -> Result<(), ProviderFailure> {
    // External UUIDs need not be v7; canonical format disallows path/query syntax.
    if value.len() != 36
        || !value.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
            }
        })
    {
        return Err(failure(
            op,
            FailureKind::InvalidInput,
            RateObservation::default(),
        ));
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct Cursor {
    org: String,
    connection: String,
    namespace: String,
    path: String,
    limit: usize,
    page: u32,
}
fn encode_cursor(
    scope: &ResourceScope,
    path: &str,
    limit: usize,
    page: u32,
    key: &[u8],
    op: Operation,
) -> Result<Continuation, ProviderFailure> {
    let value = Cursor {
        org: scope.organization_id.to_string(),
        connection: scope.connection_id.to_string(),
        namespace: scope.namespace.as_str().to_owned(),
        path: path.to_owned(),
        limit,
        page,
    };
    let body = serde_json::to_vec(&value)
        .map_err(|_| failure(op, FailureKind::InvalidData, RateObservation::default()))?;
    let tag = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), &body);
    Continuation::new(format!(
        "{}.{}",
        URL_SAFE_NO_PAD.encode(&body),
        URL_SAFE_NO_PAD.encode(tag.as_ref())
    ))
    .map_err(|_| failure(op, FailureKind::InvalidData, RateObservation::default()))
}
fn decode_cursor(
    cursor: Option<&Continuation>,
    scope: &ResourceScope,
    path: &str,
    limit: usize,
    key: &[u8],
    op: Operation,
) -> Result<u32, ProviderFailure> {
    let invalid = || {
        failure(
            op,
            FailureKind::InvalidContinuation,
            RateObservation::default(),
        )
    };
    let Some(cursor) = cursor else { return Ok(0) };
    let (body, tag) = cursor.as_str().split_once('.').ok_or_else(invalid)?;
    let body = URL_SAFE_NO_PAD.decode(body).map_err(|_| invalid())?;
    let tag = URL_SAFE_NO_PAD.decode(tag).map_err(|_| invalid())?;
    hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256, key), &body, &tag).map_err(|_| invalid())?;
    let cursor: Cursor = serde_json::from_slice(&body).map_err(|_| invalid())?;
    if cursor.org != scope.organization_id.to_string()
        || cursor.connection != scope.connection_id.to_string()
        || cursor.namespace != scope.namespace.as_str()
        || cursor.path != path
        || cursor.limit != limit
        || cursor.page == 0
        || cursor.page >= MAX_PAGES
    {
        return Err(invalid());
    }
    Ok(cursor.page)
}

fn parse_rate(headers: &reqwest::header::HeaderMap) -> RateObservation {
    let parse = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u32>().ok())
    };
    RateObservation {
        remaining: parse("x-ratelimit-remaining"),
        reset_at: headers
            .get("x-ratelimit-reset")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<i64>().ok())
            .and_then(|v| v.checked_mul(1_000_000))
            .and_then(|v| UtcTimestamp::from_unix_timestamp_micros(v).ok()),
        retry_after_seconds: parse("retry-after"),
    }
}
fn metadata(op: Operation, rate: RateObservation) -> ProviderMetadata {
    ProviderMetadata {
        provider: ProviderKind::Ticket,
        operation: op,
        request_id: None,
        delivery_id: None,
        action_id: None,
        requested_version: VersionLabel::new("v1").ok(),
        observed_version: None,
        rate,
    }
}
fn failure(op: Operation, kind: FailureKind, rate: RateObservation) -> ProviderFailure {
    ProviderFailure {
        kind,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(metadata(op, rate)),
    }
}

fn request_failure(
    op: Operation,
    kind: FailureKind,
    rate: RateObservation,
    uncertain: bool,
) -> ProviderFailure {
    let mut error = failure(op, kind, rate);
    if uncertain {
        error.certainty = EffectCertainty::Unknown;
    }
    error
}

#[path = "setup.rs"]
mod setup;
