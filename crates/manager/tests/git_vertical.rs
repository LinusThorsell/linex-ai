//! Real browser/session/RBAC/encryption/application/PostgreSQL GitHub slice.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::{
    AuthenticatedUserContext, BoxFuture, CreateOrganizationCommand, CsrfToken, IdempotencyInput,
    IdentityBootstrapRepository, NormalizedProviderIdentity, PlatformAdminContext,
    PlatformGlobalAdministrationRepository, PlatformScope, ProtocolSecret, SessionIssue,
    SessionIssuer, SessionVerifierHash, authorize_platform_administrator,
    git_connections::{
        APP_PERMISSIONS,
        discovery::GitDiscoveryService,
        service::{GitConnectionService, GitInstallationFactory},
    },
    ports::providers::{
        EffectCertainty, ExternalId, FailureKind, GitInstallationAccess,
        GitInstallationDiscoveryAccess, GitInstallationProvider, InstallationAuthorization,
        InstallationCandidate, InstallationDiscoveryScope, InstallationRequestTarget,
        InstallationSnapshot, InstalledRepository, Observation, Operation, ProviderFailure,
        ProviderKind, ProviderMetadata, ProviderResult, RateObservation, RefName,
        RepositoryInspection, RepositorySelection, Resource, ResourceScope, UntrustedText,
    },
};
use linex_domain::{
    CorrelationId, DisplayName, GitHubLogin, GitHubUserId, MembershipId, NormalizedEmail,
    OrganizationId, OrganizationName, SessionId, UserId, VerifiedEmail, VerifiedEmailSnapshot,
};
use linex_manager::{
    auth::{AuthState, OsSecureRandom, hash_secret},
    config::{EnvironmentSource, ManagerConfig, SecretReader},
    encryption::Keyring,
    http::{health::UnavailableDatabaseProbe, request_context::ProxyPolicy},
};
use linex_persistence_postgres::{
    ConnectionSecurity, PostgresPersistence, RuntimeDatabaseOptions, RuntimePoolConfig,
};
use linex_provider_github::{GitHubOAuthAdapter, GitHubOAuthEndpoints};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    io,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tower::ServiceExt as _;
const CODE: &str = "synthetic-github-vertical-code-canary";
struct Configuration;
impl EnvironmentSource for Configuration {
    fn entries(&self) -> Vec<(OsString, OsString)> {
        [
            ("LINEX_ENVIRONMENT", "test"),
            ("LINEX_ENCRYPTION_ACTIVE_KEY_VERSION", "vertical-v1"),
            ("LINEX_ENCRYPTION_ACTIVE_KEY_FILE", "/synthetic/git-key"),
            (
                "LINEX_ENCRYPTION_PREVIOUS_KEY_FILES",
                "test-key-v1=/synthetic/previous-key",
            ),
        ]
        .map(|(k, v)| (k.into(), v.into()))
        .to_vec()
    }
}
impl SecretReader for Configuration {
    fn read_bounded(&self, _: &Path, _: usize) -> io::Result<Vec<u8>> {
        Ok(vec![0x37; 32])
    }
}
struct Factory {
    actors: Arc<BTreeMap<UserId, i64>>,
    calls: Arc<AtomicUsize>,
}
struct Provider {
    access: Arc<dyn GitInstallationAccess>,
    actors: Arc<BTreeMap<UserId, i64>>,
    calls: Arc<AtomicUsize>,
}
impl GitInstallationFactory for Factory {
    fn create(
        &self,
        access: Arc<dyn GitInstallationAccess>,
    ) -> Result<Arc<dyn GitInstallationProvider>, ProviderFailure> {
        Ok(Arc::new(Provider {
            access,
            actors: self.actors.clone(),
            calls: self.calls.clone(),
        }))
    }
}
fn metadata(operation: Operation) -> ProviderMetadata {
    ProviderMetadata {
        provider: ProviderKind::Git,
        operation,
        request_id: None,
        delivery_id: None,
        action_id: None,
        requested_version: None,
        observed_version: None,
        rate: RateObservation::default(),
    }
}
fn failure() -> ProviderFailure {
    ProviderFailure {
        kind: FailureKind::Denied,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(metadata(Operation::GitInstallationAuthorization)),
    }
}
fn repository(scope: &ResourceScope, id: &str) -> InstalledRepository {
    InstalledRepository {
        resource: Resource {
            scope: scope.clone(),
            id: ExternalId::new(id).unwrap(),
        },
        default_ref: Some(RefName::new("main").unwrap()),
        display_name: UntrustedText::new("example/duplicate-name").unwrap(),
        archived: false,
        disabled: false,
    }
}
impl GitInstallationProvider for Provider {
    fn discover_installations<'a>(
        &'a self,
        context: linex_application::TenantContext,
        scope: InstallationDiscoveryScope,
        auth: InstallationAuthorization,
        access: &'a dyn GitInstallationDiscoveryAccess,
    ) -> BoxFuture<'a, ProviderResult<Vec<InstallationCandidate>>> {
        Box::pin(async move {
            let linex_domain::Actor::User(actor) = context.actor() else {
                return Err(failure());
            };
            if self.actors.get(&actor) != Some(&auth.expected_actor.get())
                || auth.code.expose() != CODE.as_bytes()
            {
                return Err(failure());
            }
            let reservation = access.authorize(context, scope).await?;
            access
                .observe(scope, reservation, RateObservation::default(), false)
                .await?;
            access.recheck(context, scope).await?;
            Ok(Observation {
                value: vec![InstallationCandidate {
                    installation_id: ExternalId::new("9007199254740993").unwrap(),
                    account_name: UntrustedText::new("fixture-account").unwrap(),
                }],
                metadata: metadata(Operation::GitInstallationAuthorization),
            })
        })
    }

    fn installation_authorization_url(
        &self,
        state: &ProtocolSecret,
        challenge: &str,
        callback: &str,
    ) -> Result<String, ProviderFailure> {
        let mut url = url::Url::parse("https://github.com/login/oauth/authorize").unwrap();
        url.query_pairs_mut()
            .append_pair("state", std::str::from_utf8(state.expose()).unwrap())
            .append_pair("redirect_uri", callback)
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url.to_string())
    }
    fn verify_installation<'a>(
        &'a self,
        context: linex_application::TenantContext,
        scope: &'a ResourceScope,
        auth: InstallationAuthorization,
    ) -> BoxFuture<'a, ProviderResult<InstallationSnapshot>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let linex_domain::Actor::User(actor) = context.actor() else {
                return Err(failure());
            };
            if self.actors.get(&actor) != Some(&auth.expected_actor.get())
                || auth.code.expose() != CODE.as_bytes()
                || scope.namespace.as_str() != "123"
            {
                return Err(failure());
            }
            let reservation = self
                .access
                .authorize(
                    context,
                    scope,
                    &InstallationRequestTarget::VerifyInstallation,
                )
                .await?;
            self.access
                .recheck(
                    context,
                    scope,
                    &InstallationRequestTarget::VerifyInstallation,
                )
                .await?;
            self.access
                .observe(reservation, RateObservation::default(), false)
                .await?;
            Ok(Observation {
                value: InstallationSnapshot {
                    scope: scope.clone(),
                    account_id: ExternalId::new("88").unwrap(),
                    account_name: UntrustedText::new("example").unwrap(),
                    permissions: APP_PERMISSIONS.to_vec(),
                    repositories: vec![
                        RepositorySelection {
                            repository: repository(scope, "9007199254740993"),
                            actor_can_administer: true,
                        },
                        RepositorySelection {
                            repository: repository(scope, "9007199254740994"),
                            actor_can_administer: true,
                        },
                        RepositorySelection {
                            repository: repository(scope, "9007199254740995"),
                            actor_can_administer: false,
                        },
                    ],
                },
                metadata: metadata(Operation::GitInstallationAuthorization),
            })
        })
    }
    fn inspect_repository<'a>(
        &'a self,
        context: linex_application::TenantContext,
        r: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<RepositoryInspection>> {
        Box::pin(async move {
            let target = InstallationRequestTarget::InspectRepository(r.id.clone());
            self.access.authorize(context, &r.scope, &target).await?;
            self.access.recheck(context, &r.scope, &target).await?;
            Ok(Observation {
                value: RepositoryInspection {
                    initialized: (r.id.as_str() != "9007199254740994").then_some(true),
                    repository: repository(&r.scope, r.id.as_str()),
                    permissions: APP_PERMISSIONS.to_vec(),
                },
                metadata: metadata(Operation::GitInstallationRead),
            })
        })
    }
}
struct Reply {
    status: StatusCode,
    body: Value,
    headers: HeaderMap,
}
async fn send(
    app: &Router,
    method: &str,
    path: &str,
    cookie: &str,
    body: Option<Value>,
    headers: &[(&str, &str)],
) -> Reply {
    send_body(
        app,
        method,
        path,
        cookie,
        body.map_or_else(Body::empty, |value| Body::from(value.to_string())),
        headers,
    )
    .await
}

async fn send_body(
    app: &Router,
    method: &str,
    path: &str,
    cookie: &str,
    body: Body,
    headers: &[(&str, &str)],
) -> Reply {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("Cookie", cookie)
        .header("Origin", "http://localhost:3000")
        .header("X-CSRF-Token", URL_SAFE_NO_PAD.encode([0x43; 32]))
        .header("Content-Type", "application/json");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let mut request = request.body(body).unwrap();
    request.extensions_mut().insert(axum::extract::ConnectInfo(
        "127.0.0.1:43210".parse::<std::net::SocketAddr>().unwrap(),
    ));
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    assert_eq!(headers["cache-control"], "no-store");
    let bytes = to_bytes(response.into_body(), 65536).await.unwrap();
    assert!(!bytes.windows(CODE.len()).any(|v| v == CODE.as_bytes()));
    Reply {
        status,
        headers,
        body: if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        },
    }
}
async fn session(p: &PostgresPersistence, user: UserId, byte: u8) -> String {
    let id = SessionId::generate();
    let mut verifier = [byte; 32];
    verifier[..16].copy_from_slice(id.as_uuid().as_bytes());
    p.issue(SessionIssue {
        id,
        user_id: user,
        verifier_hash: SessionVerifierHash::new(hash_secret(b"human-session", &verifier)),
        csrf_token: CsrfToken::new([0x43; 32]),
    })
    .await
    .unwrap();
    format!("linex_session={}", URL_SAFE_NO_PAD.encode(verifier))
}
struct Fixture {
    p: Arc<PostgresPersistence>,
    app: Router,
    peer: Router,
    peer_stop: tokio::sync::watch::Sender<bool>,
    org: OrganizationId,
    owner: String,
    owner_user: UserId,
    other: String,
    other_user: UserId,
    admin: String,
    scoped_admin: PlatformAdminContext,
    calls: Arc<AtomicUsize>,
    plane_objects: Arc<plane_ingestion_vertical::WebhookObjects>,
}
#[path = "support/codex_connections_vertical.rs"]
mod codex_connections_vertical;
#[path = "support/key_lifecycle_vertical.rs"]
mod key_lifecycle_vertical;
#[path = "support/plane_ingestion_vertical.rs"]
mod plane_ingestion_vertical;
#[path = "support/task_read_vertical.rs"]
mod task_read_vertical;
#[path = "support/trace_capture.rs"]
mod trace_capture;
#[path = "support/walking_skeleton.rs"]
mod walking_skeleton;
impl Fixture {
    #[allow(
        clippy::too_many_lines,
        reason = "one fixture composition keeps the real session, authorization, encryption and persistence boundaries explicit"
    )]
    async fn new() -> Self {
        let url =
            std::env::var("LINEX_TEST_DATABASE_RUNTIME_URL").expect("isolated harness runtime URL");
        let p = Arc::new(
            PostgresPersistence::connect_lazy(
                RuntimeDatabaseOptions::parse(&url, ConnectionSecurity::Production).unwrap(),
                RuntimePoolConfig::new(4).unwrap(),
            )
            .unwrap()
            .with_project_settings(
                linex_domain::SettingsDefaults::v1(1, 7200),
                Arc::new(linex_manager::script_syntax::BashSyntaxValidator::default()),
            ),
        );
        let mut identities = Vec::new();
        for (number, login, email) in [
            (44_001, "git-api-admin", "git-api-admin@example.invalid"),
            (44_002, "git-api-owner", "git-api-owner@example.invalid"),
            (44_003, "git-api-other", "git-api-other@example.invalid"),
        ] {
            identities.push(
                p.resolve_and_refresh(NormalizedProviderIdentity {
                    github_user_id: GitHubUserId::new(number).unwrap(),
                    login: GitHubLogin::new(login.to_owned()).unwrap(),
                    display_name: DisplayName::new("Git API fixture").unwrap(),
                    verified_emails: VerifiedEmailSnapshot::new(vec![
                        VerifiedEmail::new(email.to_owned(), true).unwrap(),
                    ])
                    .unwrap(),
                })
                .await
                .unwrap(),
            );
        }
        let admin = authorize_platform_administrator(
            AuthenticatedUserContext::from_authenticated_session(
                identities[0].user_id,
                CorrelationId::generate(),
            ),
            &identities[0],
            &BTreeSet::from([44_001]),
            PlatformScope::Global,
        )
        .unwrap();
        let org = OrganizationId::generate();
        let scoped_admin = authorize_platform_administrator(
            AuthenticatedUserContext::from_authenticated_session(
                identities[0].user_id,
                CorrelationId::generate(),
            ),
            &identities[0],
            &BTreeSet::from([44_001]),
            PlatformScope::Organization(org),
        )
        .unwrap();
        p.create_organization(
            admin,
            CreateOrganizationCommand {
                organization_id: org,
                display_name: OrganizationName::new("Git API tenant").unwrap(),
                first_membership_id: MembershipId::generate(),
                first_owner_email: NormalizedEmail::new("git-api-owner@example.invalid").unwrap(),
                idempotency: IdempotencyInput {
                    key_hash: hash_secret(b"git-vertical-org-key", org.as_uuid().as_bytes()),
                    request_fingerprint: hash_secret(
                        b"git-vertical-org-request",
                        org.as_uuid().as_bytes(),
                    ),
                },
            },
        )
        .await
        .unwrap();
        let loaded = ManagerConfig::load(&Configuration, &Configuration).unwrap();
        let encryption =
            Arc::new(Keyring::from_config(loaded.config.encryption.as_ref().unwrap()).unwrap());
        let calls = Arc::new(AtomicUsize::new(0));
        let actors = Arc::new(
            identities
                .iter()
                .map(|i| (i.user_id, i.github_user_id.get()))
                .collect(),
        );
        let service = Arc::new(GitConnectionService {
            app_id: 7,
            repository: p.clone(),
            factory: Arc::new(Factory {
                actors,
                calls: calls.clone(),
            }),
            encryption: encryption.clone(),
            policy: linex_provider_github::GitHubAppFactory::default_rate_policy(),
            random: Arc::new(OsSecureRandom),
            callback_url: "http://localhost/api/v1/connections/github/callback".to_owned(),
        });
        let login = Arc::new(
            GitHubOAuthAdapter::new(
                "unused-client".into(),
                "unused-synthetic-secret".into(),
                "2026-03-10".into(),
                GitHubOAuthEndpoints::github_com(),
            )
            .unwrap(),
        );
        let mut auth = AuthState::new(
            p.clone(),
            login.clone(),
            "http://localhost/api/v1/auth/github/callback".into(),
            "http://localhost:3000/auth/complete".into(),
            "http://localhost:3000".into(),
            &loaded.config.session,
            &[44_001],
        )
        .unwrap();
        auth.github_discovery = Some(Arc::new(GitDiscoveryService {
            connections: service.clone(),
            repository: p.clone(),
        }));
        auth.github_connections = Some(service);
        auth.tasks = Some(linex_manager::http::tasks::TaskApi::new(
            p.clone(),
            loaded.config.encryption.as_ref().unwrap(),
        ));
        let (peer, peer_stop) = peer_task_replica(&url, login, &loaded.config);
        let plane_objects = Arc::new(plane_ingestion_vertical::WebhookObjects::default());
        let ingress = plane_ingestion_vertical::configure(
            &mut auth,
            p.clone(),
            encryption,
            plane_objects.clone(),
        );
        let app = linex_manager::http::router_with_provider_ingress(
            Arc::new(UnavailableDatabaseProbe),
            ProxyPolicy::default(),
            Some(auth),
            linex_manager::http::browser_security::BrowserSecurityPolicy::development(),
            None,
            Some(ingress),
        );
        let owner = session(&p, identities[1].user_id, 0x61).await;
        let other = session(&p, identities[2].user_id, 0x62).await;
        let admin = session(&p, identities[0].user_id, 0x63).await;
        Self {
            p,
            app,
            peer,
            peer_stop,
            org,
            owner,
            owner_user: identities[1].user_id,
            other,
            other_user: identities[2].user_id,
            admin,
            scoped_admin,
            calls,
            plane_objects,
        }
    }
    fn path(&self) -> String {
        format!("/api/v1/organizations/{}/connections/github", self.org)
    }
    async fn poll(&self, path: &str, cookie: &str, headers: &[(&str, &str)]) -> Value {
        for _ in 0..100 {
            let reply = send(&self.app, "GET", path, cookie, None, headers).await;
            assert_eq!(reply.status, StatusCode::OK);
            if ["succeeded", "failed", "canceled"].contains(&reply.body["state"].as_str().unwrap())
            {
                return reply.body;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("bounded GitHub operation did not terminate");
    }
}

fn peer_task_replica(
    url: &str,
    login: Arc<GitHubOAuthAdapter>,
    config: &ManagerConfig,
) -> (Router, tokio::sync::watch::Sender<bool>) {
    peer_task_replica_with_refresh(url, login, config, None)
}

fn peer_task_replica_with_refresh(
    url: &str,
    login: Arc<GitHubOAuthAdapter>,
    config: &ManagerConfig,
    refresh: Option<Arc<linex_application::workflow::plane_refresh::BrowserPlaneRefreshService>>,
) -> (Router, tokio::sync::watch::Sender<bool>) {
    let peer = Arc::new(
        PostgresPersistence::connect_lazy(
            RuntimeDatabaseOptions::parse(url, ConnectionSecurity::Production).unwrap(),
            RuntimePoolConfig::new(4).unwrap(),
        )
        .unwrap(),
    );
    let mut auth = AuthState::new(
        peer.clone(),
        login,
        "http://localhost/api/v1/auth/github/callback".into(),
        "http://localhost:3000/auth/complete".into(),
        "http://localhost:3000".into(),
        &config.session,
        &[44_001],
    )
    .unwrap();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let mut tasks =
        linex_manager::http::tasks::TaskApi::new(peer, config.encryption.as_ref().unwrap());
    tasks.close_streams_when(stopped);
    if let Some(refresh) = refresh {
        tasks.configure_plane_refresh(refresh);
    }
    auth.tasks = Some(tasks);
    (
        linex_manager::http::router_with_auth(
            Arc::new(UnavailableDatabaseProbe),
            ProxyPolicy::default(),
            Some(auth),
        ),
        stop,
    )
}
fn app_cookie(reply: &Reply) -> String {
    let value = reply.headers["set-cookie"].to_str().unwrap();
    assert!(value.contains("HttpOnly; SameSite=Lax"));
    assert!(value.contains("Max-Age=600"));
    assert!(!value.contains("Domain="));
    value.split(';').next().unwrap().to_owned()
}
fn callback_path(reply: &Reply) -> String {
    let url = url::Url::parse(reply.body["authorization_url"].as_str().unwrap()).unwrap();
    let state = url
        .query_pairs()
        .find(|(k, _)| k == "state")
        .unwrap()
        .1
        .into_owned();
    format!("/api/v1/connections/github/callback?state={state}&code={CODE}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn git_connection_vertical_contract() {
    let f = Fixture::new().await;
    let path = f.path();
    let body = json!({"installation_id":"123","display_name":"  Selected repositories  "});
    let created = send(
        &f.app,
        "POST",
        &path,
        &f.owner,
        Some(body.clone()),
        &[("Idempotency-Key", "git-vertical-create-1")],
    )
    .await;
    assert_eq!(created.status, StatusCode::ACCEPTED);
    let replay = send(
        &f.app,
        "POST",
        &path,
        &f.owner,
        Some(body),
        &[("Idempotency-Key", "git-vertical-create-1")],
    )
    .await;
    assert_eq!(created.body, replay.body);
    assert_eq!(app_cookie(&created), app_cookie(&replay));
    input_contract(&f, &path).await;
    let item = format!(
        "{path}/{}",
        created.body["connection"]["id"].as_str().unwrap()
    );
    assert_eq!(
        send(&f.app, "GET", &item, &f.other, None, &[]).await.status,
        StatusCode::NOT_FOUND
    );
    let callback = callback_path(&created);
    let cookie = format!("{}; {}", f.owner, app_cookie(&created));
    let wrong = send(&f.app, "GET", &callback, &f.other, None, &[]).await;
    assert_eq!(wrong.status, StatusCode::SEE_OTHER);
    assert_eq!(
        wrong.headers["location"],
        "http://localhost:3000/connections/github/complete"
    );
    assert_eq!(f.calls.load(Ordering::SeqCst), 0);
    let completed = send(&f.app, "GET", &callback, &cookie, None, &[]).await;
    assert_eq!(completed.status, StatusCode::SEE_OTHER);
    let location = completed.headers["location"].to_str().unwrap();
    assert!(!location.contains(CODE));
    assert!(!location.contains("state="));
    assert!(!location.contains("code="));
    let op = format!(
        "{item}/operations/{}",
        created.body["operation"]["id"].as_str().unwrap()
    );
    assert_eq!(f.poll(&op, &f.owner, &[]).await["state"], "succeeded");
    send(&f.app, "GET", &callback, &cookie, None, &[]).await;
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    eprintln!("GitHub HTTP contract authorized the installation.");
    let cursor = repository_contract(&f, &item).await;
    plane_ingestion_vertical::run(&f, created.body["connection"]["id"].as_str().unwrap()).await;
    admin_contract(&f, &item).await;
    assert_eq!(
        send(
            &f.app,
            "GET",
            &format!("{item}/repositories?limit=1&cursor={cursor}"),
            &f.owner,
            None,
            &[]
        )
        .await
        .status,
        StatusCode::PRECONDITION_FAILED
    );
    assert_eq!(
        send(
            &f.app,
            "DELETE",
            &item,
            &f.owner,
            Some(json!({})),
            &[("If-Match", "\"rev-2\"")]
        )
        .await
        .status,
        StatusCode::PRECONDITION_FAILED
    );
    let removed = send(
        &f.app,
        "DELETE",
        &item,
        &f.owner,
        Some(json!({})),
        &[("If-Match", "\"rev-3\"")],
    )
    .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
    assert_eq!(
        send(&f.app, "GET", &item, &f.owner, None, &[]).await.status,
        StatusCode::NOT_FOUND
    );
    f.p.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn github_installation_discovery_http_contract() {
    let f = Fixture::new().await;
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        installation_discovery_contract(&f),
    )
    .await
    .expect("the GitHub discovery callback and read must complete");
    f.p.close().await;
}

async fn installation_discovery_contract(f: &Fixture) {
    let path = format!("{}/discoveries", f.path());
    let started = send(
        &f.app,
        "POST",
        &path,
        &f.owner,
        Some(json!({})),
        &[("Idempotency-Key", "git-discovery-vertical")],
    )
    .await;
    assert_eq!(started.status, StatusCode::ACCEPTED);
    let id = started.body["discovery"]["discovery_id"].as_str().unwrap();
    let status_path = format!("{path}/{id}");
    let callback = callback_path(&started);
    let protocol = app_cookie(&started);
    let wrong = send(
        &f.app,
        "GET",
        &callback,
        &format!("{}; {protocol}", f.other),
        None,
        &[],
    )
    .await;
    assert_eq!(
        wrong.headers["location"],
        "http://localhost:3000/connections/github/complete"
    );
    assert_eq!(
        send(&f.app, "GET", &status_path, &f.other, None, &[])
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let completed = send(
        &f.app,
        "GET",
        &callback,
        &format!("{}; {protocol}", f.owner),
        None,
        &[],
    )
    .await;
    assert_eq!(completed.status, StatusCode::SEE_OTHER);
    assert_eq!(
        completed.headers["location"].to_str().unwrap(),
        format!(
            "http://localhost:3000/organizations/{}/connections/github?discovery={id}",
            f.org
        )
    );
    let choice = f.poll(&status_path, &f.owner, &[]).await;
    assert_eq!(choice["state"], "succeeded");
    assert_eq!(
        choice["installations"],
        json!([{"account_name":"fixture-account","installation_id":"9007199254740993"}])
    );
    let connections = send(&f.app, "GET", &f.path(), &f.owner, None, &[]).await;
    assert_eq!(connections.body["discovery_available"], true);
    assert_eq!(connections.body["items"], json!([]));
    metadata_only_repository_check(f).await;
}

async fn metadata_only_repository_check(f: &Fixture) {
    let path = f.path();
    let connected = send(
        &f.app,
        "POST",
        &path,
        &f.owner,
        Some(json!({"installation_id":"123","display_name":"Metadata-only check"})),
        &[("Idempotency-Key", "git-discovery-connect")],
    )
    .await;
    assert_eq!(connected.status, StatusCode::ACCEPTED);
    let id = connected.body["connection"]["id"].as_str().unwrap();
    let item = format!("{path}/{id}");
    let authorization = connected.body["operation"]["id"].as_str().unwrap();
    let callback = callback_path(&connected);
    let cookie = format!("{}; {}", f.owner, app_cookie(&connected));
    assert_eq!(
        send(&f.app, "GET", &callback, &cookie, None, &[])
            .await
            .status,
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        f.poll(&format!("{item}/operations/{authorization}"), &f.owner, &[])
            .await["state"],
        "succeeded"
    );
    let checked = send(
        &f.app,
        "POST",
        &format!("{item}/checks"),
        &f.owner,
        Some(json!({"repository_id":"9007199254740994"})),
        &[
            ("Idempotency-Key", "git-discovery-metadata-check"),
            ("If-Match", "\"rev-2\""),
        ],
    )
    .await;
    assert_eq!(checked.status, StatusCode::ACCEPTED);
    let operation = checked.body["id"].as_str().unwrap();
    let result = f
        .poll(&format!("{item}/operations/{operation}"), &f.owner, &[])
        .await;
    assert_eq!(result["state"], "succeeded");
    assert_eq!(result["health"], "unchecked");
    let catalog = send(
        &f.app,
        "GET",
        &format!("{item}/repositories"),
        &f.owner,
        None,
        &[],
    )
    .await;
    let checked = catalog.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "9007199254740994")
        .unwrap();
    assert_eq!(checked["health"], "unchecked");
    assert!(checked["checked_at"].is_string());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn key_lifecycle_vertical_contract() {
    let trace = trace_capture::CaptureWriter::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(trace.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();
    let f = Fixture::new().await;
    let path = f.path();
    let created = send(
        &f.app,
        "POST",
        &path,
        &f.owner,
        Some(json!({"installation_id":"123","display_name":"Scheduled rotation repository"})),
        &[("Idempotency-Key", "rotation-vertical-setup")],
    )
    .await;
    assert_eq!(created.status, StatusCode::ACCEPTED);
    let cookie = format!("{}; {}", f.owner, app_cookie(&created));
    let callback = callback_path(&created);
    assert_eq!(
        send(&f.app, "GET", &callback, &cookie, None, &[])
            .await
            .status,
        StatusCode::SEE_OTHER
    );
    let connection = created.body["connection"]["id"].as_str().unwrap();
    let operation = created.body["operation"]["id"].as_str().unwrap();
    assert_eq!(
        f.poll(
            &format!("{path}/{connection}/operations/{operation}"),
            &f.owner,
            &[]
        )
        .await["state"],
        "succeeded"
    );
    let project = plane_ingestion_vertical::map_project(&f, connection).await;
    codex_connections_vertical::connections_and_leases(&f, &project.path).await;
    codex_connections_vertical::seed_live_challenge(&f).await;
    key_lifecycle_vertical::rotation_preserves_all_families_and_stable_pins(&f).await;
    codex_connections_vertical::retired_writer_cannot_activate(&f, &project.path).await;
    let events = trace.output();
    assert!(events.contains("http_request"));
    for canary in [
        codex_connections_vertical::KEY,
        std::str::from_utf8(codex_connections_vertical::BUNDLE).unwrap(),
        std::str::from_utf8(codex_connections_vertical::DEVICE).unwrap(),
    ] {
        assert!(
            !events.contains(canary),
            "Codex auth material reached a trace"
        );
    }
    f.p.close().await;
}

#[tokio::test]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn walking_skeleton_contract() {
    let f = Fixture::new().await;
    assert_eq!(
        f.p.readiness().await,
        linex_persistence_postgres::ReadinessState::Ready
    );
    let collection = f.path();
    let created = send(
        &f.app,
        "POST",
        &collection,
        &f.owner,
        Some(json!({"installation_id":"123","display_name":"Walking skeleton repository"})),
        &[("Idempotency-Key", "walking-skeleton-installation")],
    )
    .await;
    assert_eq!(created.status, StatusCode::ACCEPTED);
    let connection = created.body["connection"]["id"].as_str().unwrap();
    let operation = created.body["operation"]["id"].as_str().unwrap();
    let cookie = format!("{}; {}", f.owner, app_cookie(&created));
    let reply = send(&f.app, "GET", &callback_path(&created), &cookie, None, &[]).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    let path = format!("{collection}/{connection}/operations/{operation}");
    assert_eq!(f.poll(&path, &f.owner, &[]).await["state"], "succeeded");
    eprintln!("Walking skeleton authorized the GitHub installation.");
    walking_skeleton::run(&f, connection).await;
    f.p.close().await;
}

async fn input_contract(f: &Fixture, path: &str) {
    for query in [
        "limit=0",
        "limit=101",
        "limit=bad",
        "unknown=1",
        "cursor=invalid",
    ] {
        let reply = send(
            &f.app,
            "GET",
            &format!("{path}?{query}"),
            &f.owner,
            None,
            &[],
        )
        .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert!(reply.body["error"]["request_id"].is_string());
    }
    for (body, status) in [
        (
            json!({"installation_id":"00123","display_name":"Invalid installation"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({"installation_id":"123","display_name":"Invalid shape","unrecognized":true}),
            StatusCode::BAD_REQUEST,
        ),
        (json!("invalid shape"), StatusCode::BAD_REQUEST),
    ] {
        let reply = send(
            &f.app,
            "POST",
            path,
            &f.owner,
            Some(body),
            &[("Idempotency-Key", "git-vertical-invalid-create-1")],
        )
        .await;
        assert_eq!(reply.status, status);
        assert!(reply.body["error"]["code"].is_string());
    }
    assert_eq!(
        send(
            &f.app,
            "POST",
            path,
            &f.owner,
            Some(json!({"installation_id":"123","display_name":"Changed request"})),
            &[("Idempotency-Key", "git-vertical-create-1")]
        )
        .await
        .status,
        StatusCode::CONFLICT
    );
    assert_eq!(
        send(
            &f.app,
            "GET",
            &format!("{path}/invalid-identifier"),
            &f.owner,
            None,
            &[]
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &f.app,
            "POST",
            path,
            &f.owner,
            Some(json!({"installation_id":"123","display_name":"Wrong CSRF proof"})),
            &[
                ("Idempotency-Key", "git-vertical-csrf-create-1"),
                ("X-CSRF-Token", "duplicate-invalid")
            ]
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(f.calls.load(Ordering::SeqCst), 0);
}
async fn repository_contract(f: &Fixture, item: &str) -> String {
    let first = send(
        &f.app,
        "GET",
        &format!("{item}/repositories?limit=1"),
        &f.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.body["items"][0]["id"], "9007199254740993");
    let cursor = first.body["next_cursor"].as_str().unwrap();
    let next = send(
        &f.app,
        "GET",
        &format!("{item}/repositories?limit=1&cursor={cursor}"),
        &f.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(next.body["items"][0]["id"], "9007199254740994");
    assert!(next.body["next_cursor"].is_null());
    let check = send(
        &f.app,
        "POST",
        &format!("{item}/checks"),
        &f.owner,
        Some(json!({"repository_id":"9007199254740993"})),
        &[
            ("If-Match", "\"rev-2\""),
            ("Idempotency-Key", "git-vertical-health-1"),
        ],
    )
    .await;
    assert_eq!(check.status, StatusCode::ACCEPTED);
    let op = format!("{item}/operations/{}", check.body["id"].as_str().unwrap());
    assert_eq!(f.poll(&op, &f.owner, &[]).await["health"], "ready");
    let forbidden = send(
        &f.app,
        "POST",
        &format!("{item}/checks"),
        &f.owner,
        Some(json!({"repository_id":"9007199254740995"})),
        &[
            ("If-Match", "\"rev-2\""),
            ("Idempotency-Key", "git-vertical-health-2"),
        ],
    )
    .await;
    assert_eq!(forbidden.status, StatusCode::NOT_FOUND);
    cursor.to_owned()
}
async fn admin_contract(f: &Fixture, item: &str) {
    let path = item.replacen("/api/v1/organizations/", "/api/v1/admin/organizations/", 1);
    assert_eq!(
        send(&f.app, "GET", &path, &f.admin, None, &[]).await.status,
        StatusCode::BAD_REQUEST
    );
    let reason = [("X-Linex-Admin-Reason", "Repository support")];
    assert_eq!(
        send(&f.app, "GET", &path, &f.admin, None, &reason)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        send(&f.app, "GET", &path, &f.owner, None, &reason)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let headers = [
        ("X-Linex-Admin-Reason", "Repository support"),
        ("If-Match", "\"rev-2\""),
        ("Idempotency-Key", "git-vertical-admin-refresh-1"),
    ];
    let started = send(
        &f.app,
        "POST",
        &format!("{path}/authorizations"),
        &f.admin,
        Some(json!({})),
        &headers,
    )
    .await;
    assert_eq!(started.status, StatusCode::ACCEPTED);
    let callback = callback_path(&started);
    let binding = app_cookie(&started);
    let (name, value) = binding.split_once('=').unwrap();
    let mut tampered: Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(value).unwrap()).unwrap();
    tampered["administrative_reason"] = json!("Changed audit meaning");
    let changed = format!(
        "{}; {name}={}",
        f.admin,
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&tampered).unwrap())
    );
    let denied = send(&f.app, "GET", &callback, &changed, None, &[]).await;
    assert_eq!(denied.status, StatusCode::SEE_OTHER);
    assert_eq!(
        denied.headers["location"],
        "http://localhost:3000/connections/github/complete"
    );
    assert_eq!(f.calls.load(Ordering::SeqCst), 1);
    let cookie = format!("{}; {binding}", f.admin);
    let accepted = send(&f.app, "GET", &callback, &cookie, None, &[]).await;
    assert!(
        accepted.headers["location"]
            .to_str()
            .unwrap()
            .contains("administrative=true")
    );
    let op = format!(
        "{path}/operations/{}",
        started.body["operation"]["id"].as_str().unwrap()
    );
    assert_eq!(f.poll(&op, &f.admin, &reason).await["state"], "succeeded");
    assert_eq!(f.calls.load(Ordering::SeqCst), 2);
}
