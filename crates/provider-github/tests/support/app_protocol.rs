//! Test-only TLS server, retaining production origins and transport policy.
#[path = "../../../../tests/contract/providers/git_read.rs"]
mod git_read_contract;
#[path = "setup_protocol.rs"]
mod setup_protocol;
use super::*;
use linex_application::{
    AuthenticatedUserContext, MembershipAuthorization, authorize_organization_member,
    connections::limiter::Reservation,
};
use linex_domain::{
    ConnectionOperationId, CorrelationId, GitHubUserId, MembershipId, OrganizationId,
    OrganizationRole, OrganizationState, ProviderConnectionId, UserId,
};
use std::fmt::Write as _;
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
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

const USER_TOKEN: &str = "synthetic-app-user-token-canary";
const INSTALL_TOKEN: &str =
    "ghs_7_synthetic_stateless_installation_token_canary.with.a.longer.format";
const CLIENT_SECRET: &str = "synthetic-app-client-secret-canary";
const NOW: i64 = 1_793_020_000;

struct FixedClock;
impl Clock for FixedClock {
    fn now(&self) -> UtcTimestamp {
        UtcTimestamp::from_unix_timestamp_micros(NOW * 1_000_000).unwrap()
    }
}
#[derive(Default)]
struct Access {
    denied: AtomicBool,
    calls: Mutex<usize>,
    rates: Mutex<Vec<(RateObservation, bool)>>,
}
impl GitInstallationAccess for Access {
    fn authorize<'a>(
        &'a self,
        _: TenantContext,
        _: &'a ResourceScope,
        target: &'a InstallationRequestTarget,
    ) -> BoxFuture<'a, Result<Reservation, ProviderFailure>> {
        Box::pin(async {
            if matches!(target, InstallationRequestTarget::InspectRepository(id)|InstallationRequestTarget::InspectSetupRepository(id) if id.as_str() != "456")
            {
                return Err(failure(Operation::GitInstallationRead, FailureKind::Denied));
            }
            if self.denied.load(Ordering::SeqCst) {
                return Err(failure(Operation::GitInstallationRead, FailureKind::Denied));
            }
            *self.calls.lock().unwrap() += 1;
            Ok(Reservation { generation: 1 })
        })
    }
    fn recheck<'a>(
        &'a self,
        _: TenantContext,
        _: &'a ResourceScope,
        _: &'a InstallationRequestTarget,
    ) -> BoxFuture<'a, Result<(), ProviderFailure>> {
        Box::pin(async {
            if self.denied.load(Ordering::SeqCst) {
                Err(failure(Operation::GitInstallationRead, FailureKind::Denied))
            } else {
                Ok(())
            }
        })
    }
    fn observe(
        &self,
        _: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        Box::pin(async move {
            self.rates.lock().unwrap().push((rate, throttled));
            Ok(())
        })
    }
}
impl GitInstallationDiscoveryAccess for Access {
    fn authorize(
        &self,
        context: TenantContext,
        scope: InstallationDiscoveryScope,
    ) -> BoxFuture<'_, Result<Reservation, ProviderFailure>> {
        Box::pin(async move {
            GitInstallationDiscoveryAccess::recheck(self, context, scope).await?;
            *self.calls.lock().unwrap() += 1;
            Ok(Reservation { generation: 1 })
        })
    }

    fn recheck(
        &self,
        context: TenantContext,
        scope: InstallationDiscoveryScope,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        Box::pin(async move {
            if self.denied.load(Ordering::SeqCst)
                || scope.organization_id != context.organization_id()
                || scope.actor.get() != 42
            {
                return Err(failure(
                    Operation::GitInstallationAuthorization,
                    FailureKind::Denied,
                ));
            }
            Ok(())
        })
    }

    fn observe(
        &self,
        _: InstallationDiscoveryScope,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        GitInstallationAccess::observe(self, reservation, rate, throttled)
    }
}

#[derive(Clone)]
struct Reply {
    status: u16,
    body: String,
    headers: Vec<(String, String)>,
    revoke: bool,
}
#[allow(clippy::needless_pass_by_value)]
fn reply(value: serde_json::Value) -> Reply {
    Reply {
        status: 200,
        body: value.to_string(),
        headers: Vec::new(),
        revoke: false,
    }
}
#[derive(Debug)]
struct Captured {
    line: String,
    api_version: Option<String>,
    authorization: &'static str,
    body: Option<serde_json::Value>,
}
struct Fixture {
    adapter: GitHubAppAdapter,
    access: Arc<Access>,
    requests: Arc<Mutex<Vec<Captured>>>,
    directory: PathBuf,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}
fn command(directory: &Path, args: &[&str]) {
    assert!(
        Command::new("openssl")
            .args(args)
            .current_dir(directory)
            .output()
            .expect("declared OpenSSL fixture dependency")
            .status
            .success(),
        "synthetic TLS key generation succeeds"
    );
}
#[allow(clippy::too_many_lines)]
async fn fixture(replies: Vec<Reply>) -> Fixture {
    let directory = std::env::temp_dir().join(format!(
        "linex-github-app-protocol-{}",
        ProviderConnectionId::generate()
    ));
    std::fs::create_dir(&directory).unwrap();
    command(
        &directory,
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
            "/CN=api.github.com",
            "-addext",
            "subjectAltName=DNS:api.github.com,DNS:github.com",
            "-addext",
            "basicConstraints=critical,CA:FALSE",
            "-addext",
            "extendedKeyUsage=serverAuth",
        ],
    );
    command(
        &directory,
        &[
            "x509", "-in", "cert.pem", "-outform", "DER", "-out", "cert.der",
        ],
    );
    command(
        &directory,
        &[
            "pkcs8", "-topk8", "-nocrypt", "-in", "key.pem", "-outform", "DER", "-out", "key.der",
        ],
    );
    command(
        &directory,
        &[
            "rsa",
            "-in",
            "key.pem",
            "-RSAPublicKey_out",
            "-outform",
            "DER",
            "-out",
            "public.der",
        ],
    );
    let cert = std::fs::read(directory.join("cert.der")).unwrap();
    let key = std::fs::read(directory.join("key.der")).unwrap();
    let public = std::fs::read(directory.join("public.der")).unwrap();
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
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = requests.clone();
    let access = Arc::new(Access::default());
    let control = access.clone();
    let task = tokio::spawn(async move {
        for reply in replies {
            let (stream, _) = listener.accept().await.unwrap();
            let mut stream = acceptor.accept(stream).await.unwrap();
            let mut bytes = Zeroizing::new(Vec::new());
            let mut buffer = [0; 2048];
            let header_end = loop {
                let count = stream.read(&mut buffer).await.unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
                assert!(bytes.len() <= 32_768);
                if let Some(end) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
                    break end + 4;
                }
            };
            let raw = std::str::from_utf8(&bytes[..header_end]).unwrap();
            let mut lines = raw.split("\r\n");
            let line = lines.next().unwrap().to_owned();
            let headers: BTreeMap<_, _> = lines
                .filter_map(|line| line.split_once(':'))
                .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_owned()))
                .collect();
            let length: usize = headers
                .get("content-length")
                .map_or(0, |v| v.parse().unwrap());
            let authorization = match headers.get("authorization").map(String::as_str) {
                Some(value) if value == format!("Bearer {USER_TOKEN}") => "user",
                Some(value) if value == format!("Bearer {INSTALL_TOKEN}") => "installation",
                Some(value) => {
                    let raw = value.strip_prefix("Bearer ").expect("bearer JWT");
                    let parts: Vec<_> = raw.split('.').collect();
                    assert_eq!(parts.len(), 3);
                    let signed = format!("{}.{}", parts[0], parts[1]);
                    let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
                    ring::signature::UnparsedPublicKey::new(
                        &ring::signature::RSA_PKCS1_2048_8192_SHA256,
                        &public,
                    )
                    .verify(signed.as_bytes(), &signature)
                    .expect("JWT signature verifies independently");
                    let claims: serde_json::Value =
                        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
                    assert_eq!(
                        claims,
                        serde_json::json!({"iat": NOW - 60, "exp": NOW + 540, "iss": "7"})
                    );
                    "app"
                }
                None => "none",
            };
            let api_version = headers.get("x-github-api-version").cloned();
            while bytes.len() < header_end + length {
                let count = stream.read(&mut buffer).await.unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
                assert!(bytes.len() <= 32_768);
            }
            let body = if line.contains("/login/oauth/access_token") {
                let form: BTreeMap<_, _> =
                    url::form_urlencoded::parse(&bytes[header_end..]).collect();
                assert!(
                    form.get("client_secret")
                        .is_some_and(|v| v == CLIENT_SECRET)
                );
                assert!(form.get("client_id").is_some_and(|v| v == "Iv1.synthetic"));
                assert!(
                    form.get("code_verifier")
                        .is_some_and(|v| v == &"a".repeat(43))
                );
                assert!(!form.contains_key("scope"));
                None
            } else if length > 0 {
                Some(serde_json::from_slice(&bytes[header_end..]).unwrap())
            } else {
                None
            };
            captured.lock().unwrap().push(Captured {
                line,
                api_version,
                authorization,
                body,
            });
            if reply.revoke {
                control.denied.store(true, Ordering::SeqCst);
            }
            let mut response = format!(
                "HTTP/1.1 {} Fixture\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n",
                reply.status,
                reply.body.len()
            );
            for (k, v) in reply.headers {
                write!(response, "{k}: {v}\r\n").unwrap();
            }
            response.push_str("\r\n");
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.write_all(reply.body.as_bytes()).await.unwrap();
            let _ = stream.shutdown().await;
        }
    });
    let key = ProtocolSecret::new(std::fs::read(directory.join("key.pem")).unwrap());
    let mut adapter = GitHubAppAdapter::new(
        7,
        "Iv1.synthetic".into(),
        ProtocolSecret::new(CLIENT_SECRET.as_bytes().to_vec()),
        &key,
        access.clone(),
        Arc::new(FixedClock),
    )
    .unwrap();
    adapter.client = GitHubAppAdapter::client_builder()
        .add_root_certificate(reqwest::Certificate::from_der(&cert).unwrap())
        .resolve("api.github.com", address)
        .resolve("github.com", address)
        .build()
        .unwrap();
    Fixture {
        adapter,
        access,
        requests,
        directory,
        task,
    }
}
fn context() -> TenantContext {
    let organization_id = OrganizationId::generate();
    let user_id = UserId::generate();
    authorize_organization_member(
        AuthenticatedUserContext::from_authenticated_session(user_id, CorrelationId::generate()),
        organization_id,
        MembershipAuthorization {
            user_id,
            organization_id,
            organization_state: OrganizationState::Active,
            membership_id: MembershipId::generate(),
            role: OrganizationRole::Owner,
        },
    )
    .unwrap()
    .tenant_context()
}
fn scope(ctx: TenantContext) -> ResourceScope {
    ResourceScope {
        organization_id: ctx.organization_id(),
        connection_id: ProviderConnectionId::generate(),
        namespace: ExternalId::new("123").unwrap(),
    }
}
fn authorization() -> InstallationAuthorization {
    InstallationAuthorization {
        expected_actor: GitHubUserId::new(42).unwrap(),
        code: ProtocolSecret::new(b"synthetic-app-code".to_vec()),
        pkce_verifier: ProtocolSecret::new(vec![b'a'; 43]),
        callback_url: "https://linex.example.com/api/v1/connections/github/callback".into(),
    }
}
fn token_reply() -> Reply {
    reply(
        serde_json::json!({"access_token": USER_TOKEN,"token_type":"bearer","scope":"","refresh_token":"synthetic-discarded-refresh"}),
    )
}
fn installation() -> serde_json::Value {
    serde_json::json!({"id":123,"app_id":7,"account":{"id":88,"login":"example-org"},"repository_selection":"selected",
        "permissions":{"metadata":"read","contents":"write"},"suspended_at":null,"future_field":{"ignored":true}})
}
fn repo(id: i64) -> serde_json::Value {
    serde_json::json!({"id":id,"full_name":format!("example-org/repo-{id}"),"default_branch":"main","owner":{"id":88,"login":"example-org"},"archived":false,"disabled":false,"permissions":{"admin":true},"additive":true})
}
fn verification_replies() -> Vec<Reply> {
    vec![
        token_reply(),
        reply(serde_json::json!({"id":42})),
        reply(serde_json::json!({"total_count":1,"installations":[installation()]})),
        reply(serde_json::json!({"total_count":1,"repositories":[repo(456)]})),
    ]
}
fn inspection_replies() -> Vec<Reply> {
    let expires = UtcTimestamp::from_unix_timestamp_micros((NOW + 3600) * 1_000_000)
        .unwrap()
        .to_string();
    vec![
        reply(installation()),
        reply(
            serde_json::json!({"token":INSTALL_TOKEN,"expires_at":expires,"permissions":{"metadata":"read"},"repository_selection":"selected","repositories":[{"id":456}]}),
        ),
        reply(serde_json::json!({"total_count":1,"repositories":[repo(456)]})),
    ]
}

fn discovery_scope(ctx: TenantContext) -> InstallationDiscoveryScope {
    InstallationDiscoveryScope {
        organization_id: ctx.organization_id(),
        attempt_id: ConnectionOperationId::generate(),
        app_id: 7,
        actor: GitHubUserId::new(42).unwrap(),
    }
}

#[tokio::test]
async fn consent_first_discovery_requires_a_selected_installation_with_an_administered_repository()
{
    let mut read_only = installation();
    read_only["id"] = 124.into();
    read_only["account"]["login"] = "read-only-org".into();

    let mut wrong_app = installation();
    wrong_app["id"] = 125.into();
    wrong_app["app_id"] = 8.into();

    let mut suspended = installation();
    suspended["id"] = 126.into();
    suspended["suspended_at"] = "2026-10-12T00:00:00Z".into();

    let mut all = installation();
    all["id"] = 127.into();
    all["repository_selection"] = "all".into();

    let mut read_only_repo = repo(457);
    read_only_repo["permissions"]["admin"] = false.into();

    let fixture = fixture(vec![
        token_reply(),
        reply(serde_json::json!({"id":42})),
        reply(serde_json::json!({"total_count":5,"installations":[installation(),read_only,wrong_app,suspended,all]})),
        reply(serde_json::json!({"total_count":1,"repositories":[repo(456)]})),
        reply(serde_json::json!({"total_count":1,"repositories":[read_only_repo]})),
    ]).await;
    let context = context();
    let result = fixture
        .adapter
        .discover_installations(
            context,
            discovery_scope(context),
            authorization(),
            fixture.access.as_ref(),
        )
        .await
        .unwrap();

    let [candidate] = result.value.as_slice() else {
        panic!("Expected one administered installation")
    };
    assert_eq!(candidate.installation_id.as_str(), "123");
    assert_eq!(*fixture.access.calls.lock().unwrap(), 5);
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests.len(), 5);
    assert!(
        requests[3]
            .line
            .starts_with("GET /user/installations/123/repositories?")
    );
    assert!(
        requests[4]
            .line
            .starts_with("GET /user/installations/124/repositories?")
    );
    assert!(
        requests[1..]
            .iter()
            .all(|request| request.authorization == "user")
    );
    assert!(!format!("{result:?}").contains(USER_TOKEN));
}

#[tokio::test]
async fn consent_first_discovery_rejects_cross_tenant_callbacks_and_wrong_github_users() {
    let wrong_user = fixture(vec![token_reply(), reply(serde_json::json!({"id":43}))]).await;
    let context = context();
    let scope = discovery_scope(context);
    let mut foreign_scope = scope;
    foreign_scope.organization_id = OrganizationId::generate();

    let failed = wrong_user
        .adapter
        .discover_installations(
            context,
            foreign_scope,
            authorization(),
            wrong_user.access.as_ref(),
        )
        .await
        .unwrap_err();
    assert_eq!(failed.kind, FailureKind::Denied);
    assert!(wrong_user.requests.lock().unwrap().is_empty());

    let failed = wrong_user
        .adapter
        .discover_installations(context, scope, authorization(), wrong_user.access.as_ref())
        .await
        .unwrap_err();
    assert_eq!(failed.kind, FailureKind::Denied);
    assert_eq!(wrong_user.requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn app_authorization_is_separate_and_verifies_actor_installation_and_selected_repositories() {
    let f = fixture(verification_replies()).await;
    let context = context();
    let scope = scope(context);
    let state = ProtocolSecret::new(URL_SAFE_NO_PAD.encode([1; 32]).into_bytes());
    let url = f
        .adapter
        .installation_authorization_url(
            &state,
            &URL_SAFE_NO_PAD.encode([2; 32]),
            &authorization().callback_url,
        )
        .unwrap();
    let url = Url::parse(&url).unwrap();
    let pairs: BTreeMap<_, _> = url.query_pairs().collect();
    assert_eq!(url.host_str(), Some("github.com"));
    assert_eq!(pairs.get("client_id").unwrap(), "Iv1.synthetic");
    assert!(!pairs.contains_key("scope"));
    let result = f
        .adapter
        .verify_installation(context, &scope, authorization())
        .await
        .unwrap();
    assert_eq!(result.value.scope, scope);
    assert_eq!(result.value.account_id.as_str(), "88");
    assert_eq!(result.value.repositories.len(), 1);
    assert_eq!(
        result.value.repositories[0].repository.resource.id.as_str(),
        "456"
    );
    assert_eq!(
        result.value.repositories[0]
            .repository
            .default_ref
            .as_ref()
            .unwrap()
            .as_str(),
        "main"
    );
    let requests = f.requests.lock().unwrap();
    assert_eq!(requests.len(), 4);
    assert_eq!(requests[0].authorization, "none");
    for request in &requests[1..] {
        assert_eq!(request.authorization, "user");
        assert_eq!(request.api_version.as_deref(), Some(GITHUB_APP_API_VERSION));
    }
    let formatted = format!("{:?} {result:?} {requests:?}", f.adapter);
    for secret in [
        USER_TOKEN,
        INSTALL_TOKEN,
        CLIENT_SECRET,
        "synthetic-app-code",
        "synthetic-discarded-refresh",
    ] {
        assert!(!formatted.contains(secret));
    }
}

#[tokio::test]
async fn spoofed_actor_installation_app_all_repository_or_suspended_grants_fail_closed() {
    for variant in 0..5 {
        let mut replies = verification_replies();
        if variant == 0 {
            replies[1] = reply(serde_json::json!({"id":99}));
        } else {
            let mut installation = installation();
            match variant {
                1 => installation["id"] = 124.into(),
                2 => installation["app_id"] = 8.into(),
                3 => installation["repository_selection"] = "all".into(),
                _ => installation["suspended_at"] = "2026-10-26T00:00:00Z".into(),
            }
            replies[2] = reply(serde_json::json!({"total_count":1,"installations":[installation]}));
        }
        let f = fixture(replies).await;
        let ctx = context();
        let scope = scope(ctx);
        assert_eq!(
            f.adapter
                .verify_installation(ctx, &scope, authorization())
                .await
                .unwrap_err()
                .kind,
            FailureKind::Denied
        );
        assert!(f.requests.lock().unwrap().len() <= 3);
    }
}

#[tokio::test]
async fn repository_inspection_mints_one_repo_metadata_token_and_validates_scope_expiry_and_signature()
 {
    let f = fixture(inspection_replies()).await;
    let ctx = context();
    let scope = scope(ctx);
    let resource = Resource {
        scope,
        id: ExternalId::new("456").unwrap(),
    };
    let result = git_read_contract::repository_read(
        f.adapter.inspect_repository(ctx, &resource),
        &git_read_contract::ReadExpectation {
            resource: resource.clone(),
            default_ref: Some(RefName::new("main").unwrap()),
            operation: Operation::GitInstallationRead,
            request_id: None,
            requested_version: Some(VersionLabel::new(GITHUB_APP_API_VERSION).unwrap()),
            observed_version: None,
        },
        |r| (&r.repository.resource, r.repository.default_ref.as_ref()),
    )
    .await
    .unwrap();
    assert_eq!(result.value.repository.resource.id.as_str(), "456");
    assert_eq!(result.value.initialized, None);
    let requests = f.requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].authorization, "app");
    assert_eq!(requests[1].authorization, "app");
    assert_eq!(requests[2].authorization, "installation");
    assert_eq!(
        requests[1].body,
        Some(serde_json::json!({"repository_ids":[456],"permissions":{"metadata":"read"}}))
    );
    for r in &*requests {
        assert_eq!(r.api_version.as_deref(), Some(GITHUB_APP_API_VERSION));
    }
    assert!(!format!("{result:?} {requests:?}").contains(INSTALL_TOKEN));
}

#[tokio::test]
async fn credential_echoes_in_success_and_error_diagnostic_headers_never_cross_the_port() {
    let ctx = context();
    let resource = Resource {
        scope: scope(ctx),
        id: ExternalId::new("456").unwrap(),
    };
    let mut replies = inspection_replies();
    replies[2].headers.push((
        "x-github-request-id".into(),
        format!("echo-{INSTALL_TOKEN}"),
    ));
    replies[2]
        .headers
        .push(("x-github-api-version-selected".into(), CLIENT_SECRET.into()));
    let f = fixture(replies).await;
    let result = f.adapter.inspect_repository(ctx, &resource).await.unwrap();
    assert!(result.metadata.request_id.is_none());
    assert!(result.metadata.observed_version.is_none());
    drop(f);
    let mut replies = verification_replies();
    let authorization = authorization();
    let code = authorization.code.expose_text().unwrap().to_owned();
    let verifier = authorization
        .pkce_verifier
        .expose_text()
        .unwrap()
        .to_owned();
    replies[1].status = 403;
    replies[1]
        .headers
        .push(("x-github-request-id".into(), code));
    replies[1]
        .headers
        .push(("x-github-api-version-selected".into(), verifier));
    let f = fixture(replies).await;
    let error = f
        .adapter
        .verify_installation(ctx, &resource.scope, authorization)
        .await
        .unwrap_err();
    assert!(error.metadata.request_id.is_none());
    assert!(error.metadata.observed_version.is_none());
    drop(f);
    let mut replies = inspection_replies();
    replies[2]
        .headers
        .push(("x-github-request-id".into(), "SAFE:REQUEST:1234".into()));
    replies[2].headers.push((
        "x-github-api-version-selected".into(),
        GITHUB_APP_API_VERSION.into(),
    ));
    let f = fixture(replies).await;
    let result = f.adapter.inspect_repository(ctx, &resource).await.unwrap();
    assert_eq!(
        result.metadata.request_id.unwrap().as_str(),
        "SAFE:REQUEST:1234"
    );
    assert_eq!(
        result.metadata.observed_version.unwrap().as_str(),
        GITHUB_APP_API_VERSION
    );
}

#[tokio::test]
async fn unused_refresh_tokens_cannot_escape_through_later_metadata_or_repository_names() {
    for echoed_name in [false, true] {
        let mut replies = verification_replies();
        if echoed_name {
            let mut body: serde_json::Value = serde_json::from_str(&replies[3].body).unwrap();
            body["repositories"][0]["full_name"] =
                serde_json::Value::String("synthetic-discarded-refresh".into());
            replies[3].body = body.to_string();
        } else {
            replies[3].headers.push((
                "x-github-request-id".into(),
                "synthetic-discarded-refresh".into(),
            ));
            replies[3].headers.push((
                "x-github-api-version-selected".into(),
                "synthetic-discarded-refresh".into(),
            ));
        }
        let f = fixture(replies).await;
        let context = context();
        let scope = scope(context);
        let result = f
            .adapter
            .verify_installation(context, &scope, authorization())
            .await;
        if echoed_name {
            assert_eq!(result.unwrap_err().kind, FailureKind::InvalidData);
        } else {
            let observation = result.unwrap();
            assert!(observation.metadata.request_id.is_none());
            assert!(observation.metadata.observed_version.is_none());
        }
    }
}

#[tokio::test]
async fn excess_or_wrong_token_scope_and_unbounded_expiry_are_rejected_before_repository_read() {
    for variant in 0..5 {
        let mut replies = inspection_replies();
        let mut token: serde_json::Value = serde_json::from_str(&replies[1].body).unwrap();
        match variant {
            0 => token["permissions"]["contents"] = "write".into(),
            1 => token["repositories"] = serde_json::json!([{"id":456},{"id":999}]),
            2 => token["repositories"] = serde_json::json!([{"id":999}]),
            3 => token["repository_selection"] = "all".into(),
            _ => token["expires_at"] = "2099-01-01T00:00:00Z".into(),
        }
        replies[1] = reply(token);
        let f = fixture(replies).await;
        let ctx = context();
        let scope = scope(ctx);
        assert_eq!(
            f.adapter
                .inspect_repository(
                    ctx,
                    &Resource {
                        scope,
                        id: ExternalId::new("456").unwrap()
                    }
                )
                .await
                .unwrap_err()
                .kind,
            FailureKind::InvalidData
        );
        assert_eq!(f.requests.lock().unwrap().len(), 2);
    }
}

#[tokio::test]
async fn discovery_pagination_is_complete_bounded_deduplicated_and_never_follows_provider_links() {
    let mut replies = verification_replies();
    replies[3] = reply(
        serde_json::json!({"total_count":101,"repositories":(1..=100).map(repo).collect::<Vec<_>>()}),
    );
    replies[3].headers.push((
        "Link".into(),
        "<https://evil.example/steal>; rel=\"next\"".into(),
    ));
    replies.push(reply(
        serde_json::json!({"total_count":101,"repositories":[repo(101)]}),
    ));
    let f = fixture(replies).await;
    let ctx = context();
    let scope = scope(ctx);
    assert_eq!(
        f.adapter
            .verify_installation(ctx, &scope, authorization())
            .await
            .unwrap()
            .value
            .repositories
            .len(),
        101
    );
    assert!(f.requests.lock().unwrap()[4].line.contains("page=2"));
    for variant in 0..3 {
        let mut replies = verification_replies();
        replies[3] = match variant {
            0 => reply(serde_json::json!({"total_count":2,"repositories":[repo(456),repo(456)]})),
            1 => reply(serde_json::json!({"total_count":1001,"repositories":[]})),
            _ => reply(serde_json::json!({"total_count":2,"repositories":[repo(456)]})),
        };
        let f = fixture(replies).await;
        assert_eq!(
            f.adapter
                .verify_installation(ctx, &scope, authorization())
                .await
                .unwrap_err()
                .kind,
            FailureKind::InvalidData
        );
    }
}

#[tokio::test]
async fn denied_missing_throttled_redirect_malformed_and_revoked_results_remain_distinct_and_safe()
{
    for (status, kind) in [
        (401, FailureKind::Denied),
        (403, FailureKind::Denied),
        (404, FailureKind::Missing),
        (429, FailureKind::Throttled),
        (302, FailureKind::InvalidData),
        (503, FailureKind::Transient),
    ] {
        let mut response = reply(serde_json::json!({"message":INSTALL_TOKEN}));
        response.status = status;
        response
            .headers
            .push(("location".into(), "https://evil.example/steal".into()));
        if status == 429 {
            response.headers.push(("retry-after".into(), "73".into()));
        }
        let f = fixture(vec![response]).await;
        let ctx = context();
        let scope = scope(ctx);
        let error = f
            .adapter
            .inspect_repository(
                ctx,
                &Resource {
                    scope,
                    id: ExternalId::new("456").unwrap(),
                },
            )
            .await
            .unwrap_err();
        assert_eq!(error.kind, kind);
        assert!(!format!("{error:?} {error}").contains(INSTALL_TOKEN));
        if status == 429 {
            assert_eq!(error.metadata.rate.retry_after_seconds, Some(73));
            assert!(f.access.rates.lock().unwrap()[0].1);
        }
        assert_eq!(f.requests.lock().unwrap().len(), 1);
    }
    let mut replies = verification_replies();
    replies[1].revoke = true;
    let f = fixture(replies).await;
    let ctx = context();
    let scope = scope(ctx);
    assert_eq!(
        f.adapter
            .verify_installation(ctx, &scope, authorization())
            .await
            .unwrap_err()
            .kind,
        FailureKind::Denied
    );
    assert_eq!(f.requests.lock().unwrap().len(), 2);
    let mut replies = verification_replies();
    replies[3].body = "malformed".into();
    let f = fixture(replies).await;
    assert_eq!(
        f.adapter
            .verify_installation(ctx, &scope, authorization())
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidData
    );
}

#[tokio::test]
async fn cross_tenant_and_malformed_ids_fail_before_network_and_escaped_token_echoes_are_rejected()
{
    let f = fixture(vec![]).await;
    let ctx = context();
    let foreign = scope(context());
    assert_eq!(
        f.adapter
            .verify_installation(ctx, &foreign, authorization())
            .await
            .unwrap_err()
            .kind,
        FailureKind::Denied
    );
    assert_eq!(*f.access.calls.lock().unwrap(), 0);
    let mut scope = scope(ctx);
    scope.namespace = ExternalId::new("../123").unwrap();
    assert_eq!(
        f.adapter
            .verify_installation(ctx, &scope, authorization())
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidInput
    );
    let mut replies = verification_replies();
    replies[3].body = replies[3]
        .body
        .replace("example-org/repo-456", &format!("example-org/{USER_TOKEN}"))
        .replace("synthetic-app-user", "synthetic-app-\\u0075ser");
    let f = fixture(replies).await;
    scope.namespace = ExternalId::new("123").unwrap();
    assert_eq!(
        f.adapter
            .verify_installation(ctx, &scope, authorization())
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidData
    );
}

#[test]
fn exact_app_manifest_matches_reviewed_permissions_and_events() {
    let manifest: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../docs/development/github-app-manifest.json"
    ))
    .unwrap();
    let actual: BTreeMap<String, String> =
        serde_json::from_value(manifest["default_permissions"].clone()).unwrap();
    assert_eq!(
        actual,
        permission_payload(&linex_application::git_connections::APP_PERMISSIONS)
    );
    let events: Vec<String> = serde_json::from_value(manifest["default_events"].clone()).unwrap();
    assert_eq!(
        events,
        vec![
            "push",
            "pull_request",
            "pull_request_review",
            "pull_request_review_comment",
            "issue_comment",
            "check_run",
            "check_suite",
            "status",
            "workflow_run"
        ]
    );
    assert_eq!(manifest["public"], true);
    assert_eq!(manifest["request_oauth_on_install"], false);
    assert_eq!(
        manifest["hook_attributes"]["url"],
        "https://linex.example.com/api/v1/webhooks/github"
    );
    assert_eq!(
        manifest["callback_urls"],
        serde_json::json!(["https://linex.example.com/api/v1/connections/github/callback"])
    );
    assert_eq!(
        manifest["setup_url"],
        "https://linex.example.com/organizations"
    );
}

#[tokio::test]
async fn signing_accepts_github_rsa_pem_and_rejects_invalid_or_missing_keys() {
    let mut f = fixture(inspection_replies()).await;
    command(
        &f.directory,
        &[
            "rsa",
            "-in",
            "key.pem",
            "-traditional",
            "-out",
            "key-rsa.pem",
        ],
    );
    let key = ProtocolSecret::new(std::fs::read(f.directory.join("key-rsa.pem")).unwrap());
    f.adapter.signer = AppSigner::new(7, &key).unwrap();
    let ctx = context();
    let scope = scope(ctx);
    f.adapter
        .inspect_repository(
            ctx,
            &Resource {
                scope,
                id: ExternalId::new("456").unwrap(),
            },
        )
        .await
        .unwrap();
    for value in [vec![], b"not-a-private-key".to_vec(), vec![b'a'; 65_537]] {
        assert!(AppSigner::new(7, &ProtocolSecret::new(value)).is_err());
    }
    assert!(AppSigner::new(0, &key).is_err());
}

#[tokio::test]
async fn incompatible_required_fields_and_empty_repository_readiness_are_distinguished() {
    for variant in 0..2 {
        let mut replies = verification_replies();
        if variant == 0 {
            let mut data = installation();
            data.as_object_mut().unwrap().remove("suspended_at");
            replies[2] = reply(serde_json::json!({"total_count":1,"installations":[data]}));
        } else {
            let mut data = repo(456);
            data.as_object_mut().unwrap().remove("default_branch");
            replies[3] = reply(serde_json::json!({"total_count":1,"repositories":[data]}));
        }
        let f = fixture(replies).await;
        let ctx = context();
        let scope = scope(ctx);
        assert_eq!(
            f.adapter
                .verify_installation(ctx, &scope, authorization())
                .await
                .unwrap_err()
                .kind,
            FailureKind::InvalidData
        );
    }
    let mut replies = verification_replies();
    let mut data = repo(456);
    data["default_branch"] = serde_json::Value::Null;
    replies[3] = reply(serde_json::json!({"total_count":1,"repositories":[data]}));
    let f = fixture(replies).await;
    let ctx = context();
    let scope = scope(ctx);
    let snapshot = f
        .adapter
        .verify_installation(ctx, &scope, authorization())
        .await
        .unwrap()
        .value;
    assert!(snapshot.repositories[0].repository.default_ref.is_none());
}

#[tokio::test]
async fn secondary_limits_without_retry_headers_are_observed_and_guessed_repository_ids_never_reach_github()
 {
    let mut response =
        reply(serde_json::json!({"message":"You have exceeded a secondary rate limit."}));
    response.status = 403;
    response
        .headers
        .push(("x-ratelimit-remaining".into(), "4999".into()));
    let f = fixture(vec![response]).await;
    let ctx = context();
    let scope = scope(ctx);
    let error = f
        .adapter
        .inspect_repository(
            ctx,
            &Resource {
                scope: scope.clone(),
                id: ExternalId::new("456").unwrap(),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind, FailureKind::Throttled);
    assert!(f.access.rates.lock().unwrap()[0].1);
    assert_eq!(error.metadata.rate.remaining, Some(4999));
    let f = fixture(vec![]).await;
    assert_eq!(
        f.adapter
            .inspect_repository(
                ctx,
                &Resource {
                    scope,
                    id: ExternalId::new("999").unwrap()
                }
            )
            .await
            .unwrap_err()
            .kind,
        FailureKind::Denied
    );
    assert!(f.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn empty_repository_with_configured_main_remains_unknown_after_metadata_inspection() {
    let mut replies = inspection_replies();
    let mut data = repo(456);
    data["size"] = serde_json::json!(0);
    assert_eq!(data["default_branch"], "main");
    replies[2] = reply(serde_json::json!({"total_count":1,"repositories":[data]}));
    let f = fixture(replies).await;
    let ctx = context();
    let resource = Resource {
        scope: scope(ctx),
        id: ExternalId::new("456").unwrap(),
    };
    let result = f
        .adapter
        .inspect_repository(ctx, &resource)
        .await
        .unwrap()
        .value;
    assert_eq!(
        result.repository.default_ref.as_ref().unwrap().as_str(),
        "main"
    );
    assert_eq!(result.initialized, None);
    assert_eq!(
        linex_application::git_connections::repository_readiness(
            &result.repository,
            &linex_application::git_connections::APP_PERMISSIONS,
            false,
            result.initialized,
        ),
        Err(linex_application::git_connections::RepositoryReadinessFailure::InitializationUnknown)
    );
}
