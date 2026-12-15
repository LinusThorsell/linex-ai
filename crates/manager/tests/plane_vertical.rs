//! Real session/RBAC/application/encryption/PostgreSQL slice with a test-only port fixture.
use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::{
    AuthenticatedUserContext, BoxFuture, CreateOrganizationCommand, CsrfToken, IdempotencyInput,
    IdentityBootstrapRepository, NormalizedProviderIdentity,
    PlatformGlobalAdministrationRepository, PlatformScope, SessionIssue, SessionIssuer,
    SessionVerifierHash, authorize_platform_administrator,
    connections::{
        CredentialEncryption, DiscoveredProject,
        service::{ConnectionService, TicketDiscoveryFactory},
    },
    ports::providers::{
        Observation, Operation, PageRequest, ProviderFailure, ProviderKind, ProviderMetadata,
        ProviderPage, ProviderResult, RateObservation, ResourceScope, TicketDiscoveryProvider,
        TicketRequestAccess,
    },
    secrets::oci::{OciFailure, OciRegistryCheck, RegistryCredential},
};
use linex_domain::{
    CorrelationId, DisplayName, GitHubLogin, GitHubUserId, MembershipId, NormalizedEmail,
    OrganizationId, OrganizationName, SessionId, UserId, VerifiedEmail, VerifiedEmailSnapshot,
    secrets::RegistryRepository,
};
use linex_manager::{
    auth::{AuthState, OsSecureRandom, hash_secret},
    config::{EnvironmentSource, ManagerConfig, SecretReader},
    database::PostgresReadinessProbe,
    encryption::Keyring,
    http::{
        health::{ProbeStatus, ReadinessProbe, UnavailableDatabaseProbe},
        request_context::ProxyPolicy,
        router_with_auth,
    },
};
use linex_persistence_postgres::{
    ConnectionSecurity, PostgresPersistence, RuntimeDatabaseOptions, RuntimePoolConfig,
};
use linex_provider_github::{GitHubOAuthAdapter, GitHubOAuthEndpoints};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    io,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tower::ServiceExt as _;

const CANARY: &str = "synthetic-plane-vertical-key-canary";
struct FixtureRegistry;

impl OciRegistryCheck for FixtureRegistry {
    fn check<'a>(
        &'a self,
        target: &'a RegistryRepository,
        credential: RegistryCredential,
    ) -> BoxFuture<'a, Result<(), OciFailure>> {
        Box::pin(async move {
            let matched = credential.fields().is_some_and(|(username, password)| {
                username == "synthetic-registry-user"
                    && password == "synthetic-http-registry-password-once"
            });
            if target.hostname() == "registry.acme.com"
                && target.repository() == "team/release"
                && matched
            {
                Ok(())
            } else {
                Err(OciFailure::Denied)
            }
        })
    }
}
#[path = "support/project_vertical.rs"]
mod project_vertical;
#[path = "support/settings_vertical.rs"]
mod settings_vertical;
#[path = "support/setup_vertical.rs"]
mod setup_vertical;
struct Configuration;
impl EnvironmentSource for Configuration {
    fn entries(&self) -> Vec<(OsString, OsString)> {
        [
            ("LINEX_ENVIRONMENT", "test"),
            ("LINEX_ENCRYPTION_ACTIVE_KEY_VERSION", "vertical-v1"),
            ("LINEX_ENCRYPTION_ACTIVE_KEY_FILE", "/synthetic/plane-key"),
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
    calls: Arc<AtomicUsize>,
}
struct Provider {
    access: Arc<dyn TicketRequestAccess>,
    calls: Arc<AtomicUsize>,
}
impl TicketDiscoveryFactory for Factory {
    fn create(
        &self,
        access: Arc<dyn TicketRequestAccess>,
    ) -> Result<Arc<dyn TicketDiscoveryProvider>, ProviderFailure> {
        Ok(Arc::new(Provider {
            access,
            calls: self.calls.clone(),
        }))
    }
}
impl TicketDiscoveryProvider for Provider {
    fn list_projects<'a>(
        &'a self,
        context: linex_application::TenantContext,
        scope: &'a ResourceScope,
        _: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<DiscoveredProject>>> {
        Box::pin(async move {
            let permit = self
                .access
                .authorize(
                    context,
                    scope,
                    linex_application::connections::limiter::RequestPriority::Routine,
                )
                .await?;
            assert!(
                permit.credential.expose() == CANARY.as_bytes(),
                "actual AEAD checkout must reach only the provider boundary"
            );
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.access
                .observe(
                    permit.reservation,
                    RateObservation {
                        remaining: Some(40),
                        reset_at: None,
                        retry_after_seconds: None,
                    },
                    false,
                )
                .await?;
            Ok(Observation {
                value: ProviderPage {
                    items: vec![DiscoveredProject {
                        id: "ba54011f-3f3d-43cb-a02a-83a528aa69fa".into(),
                        name: "Accessible project".into(),
                    }],
                    next: None,
                },
                metadata: ProviderMetadata {
                    provider: ProviderKind::Ticket,
                    operation: Operation::TicketProjects,
                    request_id: None,
                    delivery_id: None,
                    action_id: None,
                    requested_version: None,
                    observed_version: None,
                    rate: RateObservation::default(),
                },
            })
        })
    }
}
async fn issue(p: &PostgresPersistence, user: UserId, byte: u8) -> String {
    p.issue(SessionIssue {
        id: SessionId::generate(),
        user_id: user,
        verifier_hash: SessionVerifierHash::new(hash_secret(b"human-session", &[byte; 32])),
        csrf_token: CsrfToken::new([0x43; 32]),
    })
    .await
    .unwrap();
    format!("linex_session={}", URL_SAFE_NO_PAD.encode([byte; 32]))
}
async fn request(
    app: &Router,
    method: &str,
    path: &str,
    cookie: &str,
    body: Option<Value>,
    headers: &[(&str, &str)],
) -> (StatusCode, Value) {
    let (status, value, _) = request_headers(app, method, path, cookie, body, headers).await;
    (status, value)
}
async fn request_headers(
    app: &Router,
    method: &str,
    path: &str,
    cookie: &str,
    body: Option<Value>,
    headers: &[(&str, &str)],
) -> (StatusCode, Value, axum::http::HeaderMap) {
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
    let mut request = request
        .body(body.map_or_else(Body::empty, |v| Body::from(v.to_string())))
        .unwrap();
    request.extensions_mut().insert(axum::extract::ConnectInfo(
        "127.0.0.1:43210".parse::<std::net::SocketAddr>().unwrap(),
    ));
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let response_headers = response.headers().clone();
    assert_eq!(response.headers()["cache-control"], "no-store");
    let bytes = to_bytes(response.into_body(), 1_048_576).await.unwrap();
    assert!(
        !bytes.windows(CANARY.len()).any(|v| v == CANARY.as_bytes()),
        "no public response may expose the submitted key"
    );
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, value, response_headers)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
#[allow(
    clippy::too_many_lines,
    reason = "one real session/RLS/application vertical scenario keeps all evidence together"
)]
async fn plane_connection_vertical_contract() {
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
        (40_001, "plane-api-admin", "plane-api-admin@example.invalid"),
        (40_002, "plane-api-owner", "plane-api-owner@example.invalid"),
        (40_003, "plane-api-other", "plane-api-other@example.invalid"),
    ] {
        identities.push(
            p.resolve_and_refresh(NormalizedProviderIdentity {
                github_user_id: GitHubUserId::new(number).unwrap(),
                login: GitHubLogin::new(login.to_owned()).unwrap(),
                display_name: DisplayName::new("Plane API synthetic account").unwrap(),
                verified_emails: VerifiedEmailSnapshot::new(vec![
                    VerifiedEmail::new(email.to_owned(), true).unwrap(),
                ])
                .unwrap(),
            })
            .await
            .unwrap(),
        );
    }
    let admin_user = AuthenticatedUserContext::from_authenticated_session(
        identities[0].user_id,
        CorrelationId::generate(),
    );
    let admin = authorize_platform_administrator(
        admin_user,
        &identities[0],
        &BTreeSet::from([40_001]),
        PlatformScope::Global,
    )
    .unwrap();
    let org = OrganizationId::generate();
    let other = OrganizationId::generate();
    for (id, email, key) in [
        (org, "plane-api-owner@example.invalid", 11),
        (other, "plane-api-other@example.invalid", 12),
    ] {
        p.create_organization(
            admin,
            CreateOrganizationCommand {
                organization_id: id,
                display_name: OrganizationName::new("Plane API tenant").unwrap(),
                first_membership_id: MembershipId::generate(),
                first_owner_email: NormalizedEmail::new(email).unwrap(),
                idempotency: IdempotencyInput {
                    key_hash: [key; 32],
                    request_fingerprint: [key; 32],
                },
            },
        )
        .await
        .unwrap();
    }
    let loaded = ManagerConfig::load(&Configuration, &Configuration).unwrap();
    let encryption =
        Arc::new(Keyring::from_config(loaded.config.encryption.as_ref().unwrap()).unwrap());
    let calls = Arc::new(AtomicUsize::new(0));
    let service = Arc::new(ConnectionService {
        repository: p.clone(),
        gate: p.clone(),
        encryption: encryption.clone(),
        factory: Arc::new(Factory {
            calls: calls.clone(),
        }),
        policy: linex_provider_plane::PlaneAdapter::default_rate_policy(),
        random: Arc::new(OsSecureRandom),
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
        login,
        "http://localhost/api/v1/auth/github/callback".into(),
        "http://localhost:3000/auth/complete".into(),
        "http://localhost:3000".into(),
        &loaded.config.session,
        &[40_001],
    )
    .unwrap();
    auth.plane_connections = Some(service);
    auth.secrets = Some(linex_manager::http::secrets::SecretsApi {
        repository: p.clone(),
        encryption: encryption.clone(),
        oci_checks: p.clone(),
        registry: Arc::new(FixtureRegistry),
    });
    auth.project_setup = Some(setup_vertical::state(p.clone(), encryption.clone()));
    let app = router_with_auth(
        Arc::new(UnavailableDatabaseProbe),
        ProxyPolicy::new(vec!["127.0.0.1/32".parse().unwrap()]),
        Some(auth),
    );
    let owner_cookie = issue(&p, identities[1].user_id, 0x41).await;
    let other_cookie = issue(&p, identities[2].user_id, 0x42).await;
    let admin_cookie = issue(&p, identities[0].user_id, 0x44).await;
    let path = format!("/api/v1/organizations/{org}/connections/plane");
    let body =
        json!({"display_name":"Workspace key","workspace_slug":"selected-team","api_key":CANARY});
    let (status, created) = request(
        &app,
        "POST",
        &path,
        &owner_cookie,
        Some(body.clone()),
        &[("Idempotency-Key", "plane-vertical-create-1")],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = created["id"].as_str().unwrap();
    assert_eq!(created["health"], "unchecked");
    assert!(created.get("api_key").is_none());
    assert!(created.get("ciphertext").is_none());
    let (status, replayed) = request(
        &app,
        "POST",
        &path,
        &owner_cookie,
        Some(body),
        &[("Idempotency-Key", "plane-vertical-create-1")],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(replayed["id"], id);
    let item = format!("{path}/{id}");
    assert_eq!(
        request(&app, "GET", &item, &other_cookie, None, &[])
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let (status, listed) = request(&app, "GET", &path, &owner_cookie, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    let (status, error) = request(&app, "DELETE", &item, &owner_cookie, None, &[]).await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED);
    assert!(error["error"]["request_id"].is_string());
    assert_eq!(
        request(
            &app,
            "DELETE",
            &item,
            &owner_cookie,
            None,
            &[("If-Match", "\"rev-2\"")]
        )
        .await
        .0,
        StatusCode::PRECONDITION_FAILED
    );
    assert_eq!(
        PostgresReadinessProbe::from_shared(p.clone()).check().await,
        ProbeStatus::Unhealthy
    );
    assert_eq!(
        PostgresReadinessProbe::from_shared(p.clone())
            .with_key_versions(encryption.key_versions())
            .check()
            .await,
        ProbeStatus::Healthy
    );
    let (status, op) = request(
        &app,
        "POST",
        &format!("{item}/operations"),
        &owner_cookie,
        Some(json!({"kind":"discover","workspace_slug":"selected-team"})),
        &[
            ("If-Match", "\"rev-1\""),
            ("Idempotency-Key", "plane-vertical-discover-1"),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let op_path = format!("{item}/operations/{}", op["id"].as_str().unwrap());
    assert_eq!(
        request(
            &app,
            "POST",
            &format!("{item}/operations"),
            &owner_cookie,
            Some(json!({"kind":"test","workspace_slug":"selected-team"})),
            &[
                ("If-Match", "\"rev-1\""),
                ("Idempotency-Key", "plane-vertical-discover-1")
            ]
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let mut terminal = None;
    for _ in 0..100 {
        let (status, value) = request(&app, "GET", &op_path, &owner_cookie, None, &[]).await;
        assert_eq!(status, StatusCode::OK);
        if value["state"] == "succeeded" {
            terminal = Some(value);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let terminal = terminal.expect("durable application operation must finish");
    assert_eq!(terminal["complete"], true);
    assert_eq!(terminal["projects"][0]["name"], "Accessible project");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let (_, health) = request(&app, "GET", &item, &owner_cookie, None, &[]).await;
    assert_eq!(health["health"], "healthy");
    assert!(health["checked_at"].is_string());
    let admin_item = format!("/api/v1/admin/organizations/{org}/connections/plane/{id}");
    assert_eq!(
        request(
            &app,
            "GET",
            &admin_item,
            &admin_cookie,
            None,
            &[("X-Linex-Admin-Reason", "Support inspection")]
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(
            &app,
            "GET",
            &admin_item,
            &owner_cookie,
            None,
            &[("X-Linex-Admin-Reason", "Attempt support inspection")]
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            &app,
            "DELETE",
            &item,
            &owner_cookie,
            None,
            &[("If-Match", "\"rev-1\"")]
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request(&app, "GET", &item, &owner_cookie, None, &[])
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    project_vertical::run(
        &app,
        org,
        other,
        &owner_cookie,
        &other_cookie,
        &admin_cookie,
    )
    .await;
    settings_vertical::run(
        &app,
        org,
        other,
        &owner_cookie,
        &other_cookie,
        &admin_cookie,
    )
    .await;
    setup_vertical::run(
        &app,
        org,
        other,
        &owner_cookie,
        &other_cookie,
        &admin_cookie,
    )
    .await;
    p.close().await;
}
