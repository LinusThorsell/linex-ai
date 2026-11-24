//! Test-only TLS fixture uses the production fixed origin and HTTP client policy.
use super::*;
use std::fmt::Write as _;
#[path = "../../../../tests/contract/providers/mod.rs"]
mod contracts;
use linex_application::ports::providers::PageLimit;
use linex_application::{
    AuthenticatedUserContext, MembershipAuthorization, ProtocolSecret,
    authorize_organization_member, connections::limiter::Reservation,
};
use linex_domain::{
    CorrelationId, MembershipId, OrganizationId, OrganizationRole, OrganizationState,
    ProviderConnectionId, UserId,
};
use std::{path::PathBuf, process::Command, sync::Mutex};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        ServerConfig,
        pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
    },
};

const SECRET: &[u8] = b"synthetic-plane-key-protocol-canary";
const PROJECT: &str = "6c94ca93-8482-4c1a-b05d-736529c184fd";

#[path = "setup_protocol.rs"]
mod setup_protocol;

#[derive(Clone)]
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}
#[derive(Default)]
struct Access {
    reservations: Mutex<usize>,
    rates: Mutex<Vec<RateObservation>>,
    rechecks: Mutex<usize>,
    deny_recheck_at: Mutex<Option<usize>>,
}
impl TicketRequestAccess for Access {
    fn recheck<'a>(
        &'a self,
        _: TenantContext,
        _: &'a ResourceScope,
    ) -> BoxFuture<'a, Result<(), ProviderFailure>> {
        Box::pin(async {
            let mut count = self.rechecks.lock().unwrap();
            *count += 1;
            if self
                .deny_recheck_at
                .lock()
                .unwrap()
                .is_some_and(|at| *count >= at)
            {
                return Err(failure(
                    Operation::TicketLabels,
                    FailureKind::Denied,
                    RateObservation::default(),
                ));
            }
            Ok(())
        })
    }
    fn authorize<'a>(
        &'a self,
        _: TenantContext,
        _: &'a ResourceScope,
        _: RequestPriority,
    ) -> BoxFuture<'a, Result<TicketRequestPermit, ProviderFailure>> {
        Box::pin(async {
            *self.reservations.lock().unwrap() += 1;
            Ok(TicketRequestPermit {
                credential: ProtocolSecret::new(SECRET.to_vec()),
                reservation: Reservation { generation: 1 },
                continuation_binding: b"operation-1/version-1/revision-1".to_vec(),
            })
        })
    }
    fn observe(
        &self,
        _: Reservation,
        rate: RateObservation,
        _: bool,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        Box::pin(async move {
            self.rates.lock().unwrap().push(rate);
            Ok(())
        })
    }
}
struct Fixture {
    adapter: PlaneAdapter,
    access: Arc<Access>,
    requests: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
    directory: PathBuf,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}
fn command(directory: &std::path::Path, args: &[&str]) {
    let output = Command::new("openssl")
        .args(args)
        .current_dir(directory)
        .output()
        .expect("declared openssl fixture dependency");
    assert!(
        output.status.success(),
        "synthetic TLS fixture generation must succeed"
    );
}
fn tls_configuration(directory: &std::path::Path) -> (ServerConfig, Vec<u8>) {
    command(
        directory,
        &[
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-keyout",
            "key.pem",
            "-out",
            "cert.pem",
            "-days",
            "1",
            "-nodes",
            "-subj",
            "/CN=api.plane.so",
            "-addext",
            "subjectAltName=DNS:api.plane.so",
            "-addext",
            "basicConstraints=critical,CA:FALSE",
            "-addext",
            "extendedKeyUsage=serverAuth",
        ],
    );
    command(
        directory,
        &[
            "x509", "-in", "cert.pem", "-outform", "DER", "-out", "cert.der",
        ],
    );
    command(
        directory,
        &[
            "pkcs8", "-topk8", "-nocrypt", "-in", "key.pem", "-outform", "DER", "-out", "key.der",
        ],
    );
    let cert = std::fs::read(directory.join("cert.der")).unwrap();
    let key = std::fs::read(directory.join("key.der")).unwrap();
    let config = ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![CertificateDer::from(cert.clone())],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key)),
    )
    .unwrap();
    (config, cert)
}

async fn fixture(replies: Vec<Reply>) -> Fixture {
    let directory = std::env::temp_dir().join(format!(
        "linex-plane-protocol-{}",
        ProviderConnectionId::generate()
    ));
    std::fs::create_dir(&directory).unwrap();
    let (config, cert) = tls_configuration(&directory);
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = requests.clone();
    let task = tokio::spawn(async move {
        for reply in replies {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = acceptor.accept(stream).await.unwrap();
            let mut bytes = Zeroizing::new(Vec::new());
            let mut chunk = [0_u8; 1024];
            loop {
                let n = stream.read(&mut chunk).await.unwrap();
                assert!(n > 0, "fixture request must contain bounded HTTP headers");
                bytes.extend_from_slice(&chunk[..n]);
                assert!(bytes.len() <= 8192);
                if let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                    let headers = std::str::from_utf8(&bytes[..end]).unwrap();
                    let length = headers
                        .split("\r\n")
                        .filter_map(|line| line.split_once(':'))
                        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                        .map_or(0, |(_, value)| value.trim().parse::<usize>().unwrap());
                    if bytes.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            let request = std::str::from_utf8(&bytes).unwrap();
            if request.starts_with("POST ") {
                let body: serde_json::Value =
                    serde_json::from_str(request.split_once("\r\n\r\n").unwrap().1).unwrap();
                assert_eq!(body["name"], "linex:running");
                assert_eq!(body["color"], "#6366f1");
                assert_eq!(body.as_object().unwrap().len(), 2);
            }
            let mut lines = request.split("\r\n");
            let line = lines.next().unwrap().to_owned();
            let mut correct_key = false;
            for line in lines {
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("x-api-key") {
                        correct_key = value.trim().as_bytes() == SECRET;
                    }
                    assert!(
                        !name.eq_ignore_ascii_case("authorization"),
                        "Plane uses only its API-key header"
                    );
                    if name.eq_ignore_ascii_case("host") {
                        assert_eq!(value.trim(), "api.plane.so");
                    }
                }
            }
            assert!(
                correct_key,
                "the fixture must receive the exact synthetic key"
            );
            captured.lock().unwrap().push(line);
            let mut response = format!(
                "HTTP/1.1 {} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                reply.status,
                reply.body.len()
            );
            for (k, v) in reply.headers {
                write!(&mut response, "{k}: {v}\r\n").unwrap();
            }
            response.push_str("\r\n");
            response.push_str(&reply.body);
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.shutdown().await.unwrap();
        }
    });
    let access = Arc::new(Access::default());
    let client = PlaneAdapter::client_builder()
        .resolve("api.plane.so", addr)
        .tls_certs_only([reqwest::Certificate::from_der(&cert).unwrap()])
        .build()
        .unwrap();
    Fixture {
        adapter: PlaneAdapter {
            client,
            access: access.clone(),
        },
        access,
        requests,
        task,
        directory,
    }
}
fn context() -> (TenantContext, ResourceScope) {
    let org = OrganizationId::generate();
    let user = UserId::generate();
    let auth =
        AuthenticatedUserContext::from_authenticated_session(user, CorrelationId::generate());
    let context = authorize_organization_member(
        auth,
        org,
        MembershipAuthorization {
            user_id: user,
            organization_id: org,
            membership_id: MembershipId::generate(),
            role: OrganizationRole::Owner,
            organization_state: OrganizationState::Active,
        },
    )
    .unwrap()
    .tenant_context();
    (
        context,
        ResourceScope {
            organization_id: org,
            connection_id: ProviderConnectionId::generate(),
            namespace: ExternalId::new("selected-team").unwrap(),
        },
    )
}
fn projects(next: bool) -> Reply {
    Reply {
        status: 200,
        headers: Vec::new(),
        body: format!(
            "{{\"results\":[{{\"id\":\"{PROJECT}\",\"name\":\"Shared name\",\"additive\":true}}],\"count\":1,\"next_page_results\":{next},\"next_cursor\":\"1:1:0\",\"future\":{{}}}}"
        ),
    }
}

#[tokio::test]
async fn fixed_origin_header_pagination_scope_and_additive_fields() {
    let fixture = fixture(vec![projects(true), projects(false)]).await;
    let (context, scope) = context();
    let page = PageRequest {
        limit: PageLimit::new(1).unwrap(),
        continuation: None,
    };
    let first = fixture
        .adapter
        .list_projects(context, &scope, page)
        .await
        .unwrap();
    assert_eq!(first.value.items[0].id, PROJECT);
    let next = first.value.next.unwrap();
    let mut other = scope.clone();
    other.connection_id = ProviderConnectionId::generate();
    let error = fixture
        .adapter
        .list_projects(
            context,
            &other,
            PageRequest {
                limit: PageLimit::new(1).unwrap(),
                continuation: Some(next.clone()),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind, FailureKind::InvalidContinuation);
    let second = fixture
        .adapter
        .list_projects(
            context,
            &scope,
            PageRequest {
                limit: PageLimit::new(1).unwrap(),
                continuation: Some(next),
            },
        )
        .await
        .unwrap();
    assert!(second.value.next.is_none());
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[0]
            .starts_with("GET /api/v1/workspaces/selected-team/projects/?per_page=1&order_by=id ")
    );
    assert!(requests[1].contains("cursor=1%3A1%3A0"));
}

#[tokio::test]
async fn redirects_denial_missing_throttle_malformed_oversized_and_key_echo_are_safe() {
    let mut attack = projects(false);
    attack.headers.push((
        "Location".to_owned(),
        "https://attacker.invalid/steal".to_owned(),
    ));
    attack.status = 302;
    let throttled = Reply {
        status: 429,
        headers: vec![
            ("X-RateLimit-Remaining".to_owned(), "0".to_owned()),
            ("X-RateLimit-Reset".to_owned(), "1800000000".to_owned()),
            ("Retry-After".to_owned(), "90".to_owned()),
        ],
        body: "{}".to_owned(),
    };
    let cases = vec![
        (
            Reply {
                status: 200,
                headers: vec![],
                body: projects(false)
                    .body
                    .replace("Shared name", "\\u0073ynthetic-plane-key-protocol-canary"),
            },
            FailureKind::InvalidData,
        ),
        (attack, FailureKind::Permanent),
        (
            Reply {
                status: 403,
                headers: vec![],
                body: "{}".to_owned(),
            },
            FailureKind::Denied,
        ),
        (
            Reply {
                status: 404,
                headers: vec![],
                body: "{}".to_owned(),
            },
            FailureKind::Missing,
        ),
        (throttled, FailureKind::Throttled),
        (
            Reply {
                status: 200,
                headers: vec![],
                body: "malformed".to_owned(),
            },
            FailureKind::InvalidData,
        ),
        (
            Reply {
                status: 200,
                headers: vec![],
                body: "x".repeat(MAX_BYTES + 1),
            },
            FailureKind::InvalidData,
        ),
        (
            Reply {
                status: 200,
                headers: vec![],
                body: String::from_utf8(SECRET.to_vec()).unwrap(),
            },
            FailureKind::InvalidData,
        ),
    ];
    for (reply, expected) in cases {
        let fixture = fixture(vec![reply]).await;
        let (context, scope) = context();
        let error = fixture
            .adapter
            .list_projects(context, &scope, PageRequest::default())
            .await
            .unwrap_err();
        assert_eq!(error.kind, expected);
        assert!(!format!("{error:?} {error}").contains("canary"));
        assert_eq!(fixture.requests.lock().unwrap().len(), 1);
        if expected == FailureKind::Throttled {
            assert_eq!(error.metadata.rate.retry_after_seconds, Some(90));
            assert_eq!(fixture.access.rates.lock().unwrap()[0].remaining, Some(0));
        }
    }
}

#[tokio::test]
async fn pagination_urls_and_untrusted_paths_never_receive_credentials() {
    let mut response = projects(true);
    response.body = response
        .body
        .replace("1:1:0", "https://attacker.invalid/?token=stolen");
    let fixture = fixture(vec![response]).await;
    let (context, scope) = context();
    assert_eq!(
        fixture
            .adapter
            .list_projects(context, &scope, PageRequest::default())
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidData
    );
    let before = *fixture.access.reservations.lock().unwrap();
    for namespace in [
        "../escape",
        "https://attacker.invalid",
        "team?x=y",
        "team%2fother",
        "team/other",
    ] {
        let mut attack = scope.clone();
        attack.namespace = ExternalId::new(namespace).unwrap();
        assert!(
            fixture
                .adapter
                .list_projects(context, &attack, PageRequest::default())
                .await
                .is_err()
        );
    }
    assert_eq!(*fixture.access.reservations.lock().unwrap(), before);
}

#[tokio::test]
async fn pagination_and_cardinality_bounds_reject_incomplete_results() {
    let replies = (1..=MAX_PAGES)
        .map(|number| {
            let mut reply = projects(true);
            reply.body = reply.body.replace("1:1:0", &format!("1:{number}:0"));
            reply
        })
        .collect();
    let bounded = fixture(replies).await;
    let (context, scope) = context();
    let mut page = PageRequest {
        limit: PageLimit::new(1).unwrap(),
        continuation: None,
    };
    for _ in 1..MAX_PAGES {
        let result = bounded
            .adapter
            .list_projects(context, &scope, page)
            .await
            .unwrap();
        page = PageRequest {
            limit: PageLimit::new(1).unwrap(),
            continuation: Some(result.value.next.expect("provider has more pages")),
        };
    }
    assert_eq!(
        bounded
            .adapter
            .list_projects(context, &scope, page)
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidData
    );
    assert_eq!(bounded.requests.lock().unwrap().len(), MAX_PAGES as usize);

    let mut excess = projects(false);
    let mut body: serde_json::Value = serde_json::from_str(&excess.body).unwrap();
    let item = body["results"][0].clone();
    body["results"] = serde_json::json!([item.clone(), item]);
    body["count"] = serde_json::json!(2);
    excess.body = body.to_string();
    let bounded = fixture(vec![excess]).await;
    assert_eq!(
        bounded
            .adapter
            .list_projects(
                context,
                &scope,
                PageRequest {
                    limit: PageLimit::new(1).unwrap(),
                    continuation: None
                }
            )
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidData
    );
    assert_eq!(bounded.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn work_item_reads_use_work_items_and_normalize_state_without_comment_support() {
    use linex_application::workflow::queries::TicketPriority;

    let body = format!(
        "{{\"id\":\"{PROJECT}\",\"project\":\"{PROJECT}\",\"name\":\"Untrusted title\",\"description_html\":\"<p>content</p>\",\"state\":{{\"group\":\"completed\"}},\"assignees\":[],\"labels\":[],\"updated_at\":null,\"priority\":\"urgent\",\"created_by\":\"{PROJECT}\"}}"
    );
    let fixture = fixture(vec![Reply {
        status: 200,
        headers: vec![],
        body,
    }])
    .await;
    let (context, mut scope) = context();
    scope.namespace = ExternalId::new(format!("selected-team/{PROJECT}")).unwrap();
    let resource = Resource {
        scope,
        id: ExternalId::new(PROJECT).unwrap(),
    };
    let item = fixture
        .adapter
        .read_work_item(context, &resource)
        .await
        .unwrap();
    assert_eq!(item.value.state, WorkItemState::Completed);
    assert_eq!(
        item.value.list_metadata.priority,
        Some(TicketPriority::Urgent)
    );
    assert_eq!(item.value.list_metadata.author.unwrap().as_str(), PROJECT);
    let requests = fixture.requests.lock().unwrap();
    assert!(requests[0].contains("/work-items/"));
    assert!(!requests[0].contains("/issues/"));
}

struct ReadFactory {
    adapter: PlaneAdapter,
    data: contracts::FixtureData,
}
struct NoControls;
impl contracts::FixtureControl for NoControls {
    fn set_time(&self, _: UtcTimestamp) {
        panic!("unused read-only fixture control")
    }
    fn fail_next(&self, _: Operation, _: contracts::Fault) {
        panic!("unused read-only fixture control")
    }
    fn expire_continuations(&self) {
        panic!("unused read-only fixture control")
    }
    fn machine_availability(&self, _: bool) {
        panic!("unused read-only fixture control")
    }
    fn complete_machine(&self, _: &linex_application::ports::providers::ComputeResource) {
        panic!("unused read-only fixture control")
    }
    fn complete_agent(
        &self,
        _: &linex_application::ports::providers::InvocationScope,
        _: &ExternalId,
        _: linex_application::ports::providers::AgentOutcome,
    ) {
        panic!("unused read-only fixture control")
    }
    fn ticket_observations(&self, _: &Resource, _: Vec<WorkItem>) {
        panic!("unused read-only fixture control")
    }
    fn collaboration_observations(
        &self,
        _: &Resource,
        _: Vec<linex_application::ports::providers::Collaboration>,
    ) {
        panic!("unused read-only fixture control")
    }
}
impl contracts::FixtureFactory for ReadFactory {
    type Port = PlaneAdapter;
    type Control = NoControls;
    fn fresh(&self) -> contracts::Fixture<Self::Port, Self::Control> {
        contracts::Fixture {
            port: self.adapter.clone(),
            control: NoControls,
            data: self.data.clone(),
        }
    }
}
#[tokio::test]
async fn actual_tls_adapter_runs_reusable_ticket_read_contract_with_independent_oracle() {
    let (context, mut scope) = context();
    scope.namespace = ExternalId::new(format!("selected-team/{PROJECT}")).unwrap();
    let mut data = contracts::FixtureData::synthetic();
    data.contexts[0] = context;
    data.scopes[0] = scope;
    data.resource_ids = [
        "ba54011f-3f3d-43cb-a02a-83a528aa69fa",
        "1b0fd3ec-7a96-4b4b-8a7b-1aec9c3352a0",
        "b021134f-4d15-4555-b913-d9820ff5b5cc",
    ]
    .map(|s| ExternalId::new(s).unwrap());
    data.ticket_label = ExternalId::new("a245d5b5-9bf2-4495-bba5-240048abb24b").unwrap();
    data.ticket_requested_version = VersionLabel::new("v1").ok();
    data.ticket_observed_version = None;
    let items=data.resource_ids.iter().enumerate().map(|(i,id)|serde_json::json!({"id":id.as_str(),"project":PROJECT,"name":format!("scope-0-{}",["a","b","c"][i]),"description_html":"synthetic description","state":{"group":"started"},"assignees":[],"labels":[data.ticket_label.as_str()],"updated_at":null})).collect::<Vec<_>>();
    let headers = vec![(
        "X-Request-ID".to_owned(),
        "fixture-observation-42".to_owned(),
    )];
    let mut replies = items
        .iter()
        .map(|item| Reply {
            status: 200,
            headers: headers.clone(),
            body: item.to_string(),
        })
        .collect::<Vec<_>>();
    replies.push(Reply {status:200,headers:headers.clone(),body:serde_json::json!({"results":&items[..2],"count":2,"next_page_results":true,"next_cursor":"2:1:0"}).to_string()});
    replies.push(Reply {status:200,headers,body:serde_json::json!({"results":&items[2..],"count":1,"next_page_results":false,"next_cursor":null}).to_string()});
    let fixture = fixture(replies).await;
    contracts::suites::ticket_reads(&ReadFactory {
        adapter: fixture.adapter.clone(),
        data,
    })
    .await
    .unwrap();
    assert_eq!(fixture.requests.lock().unwrap().len(), 5);
}

#[test]
fn ambient_proxy_cannot_redirect_the_production_client() {
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "http::protocol_tests::fixed_origin_header_pagination_scope_and_additive_fields",
        ])
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .env("ALL_PROXY", "http://127.0.0.1:9")
        .env("NO_PROXY", "")
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "fixed-origin TLS requests must ignore ambient proxy settings"
    );
}
