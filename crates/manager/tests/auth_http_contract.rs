use std::{
    collections::BTreeSet,
    future::Future,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use axum::{
    body::{Body, to_bytes},
    extract::ConnectInfo,
    http::{Request, StatusCode, header},
};
use linex_application::{
    AuthFailure, AuthenticatedIdentity, AuthenticatedIdentityRepository, AuthenticatedSession,
    AuthenticatedUserContext, BoxFuture, CurrentSessionInvalidator, ExternalIdentityProvider,
    IdentityBootstrapRepository, NormalizedProviderIdentity, OAuthAttemptClaim, OAuthAttemptCreate,
    OAuthAttemptStore, OAuthCallbackFinalizer, OAuthCompletion, OAuthCompletionOutcome,
    OAuthCompletionStore, OAuthFailureFinalization, OAuthLoginFinalization, PreAuthRateLimiter,
    ProtocolSecret, RetryAfterSeconds, SecureRandom, SessionAuthenticator, SessionFailure,
    SessionRecord, SessionVerifierHash,
};
use linex_domain::{
    CorrelationId, GitHubLogin, GitHubUserId, OAuthAttemptId, SessionId, UserId, UtcTimestamp,
    VerifiedEmail, VerifiedEmailSnapshot,
};
use linex_manager::{
    auth::AuthState,
    http::{
        health::{ProbeStatus, ReadinessProbe},
        request_context::ProxyPolicy,
        router_with_auth,
    },
};
use tower::ServiceExt as _;

const STATE: &str = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";
const BINDING: &str = "paWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaU";

struct HealthyProbe;

impl ReadinessProbe for HealthyProbe {
    fn check(&self) -> Pin<Box<dyn Future<Output = ProbeStatus> + Send + '_>> {
        Box::pin(async { ProbeStatus::Healthy })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AuthorizationPersistenceFailure {
    None,
    RateLimit,
    AttemptCreate,
}

struct FakeBackend {
    claim_used: AtomicBool,
    completion_create_fails: bool,
    completion_outcome: OAuthCompletionOutcome,
    rate_limit: Option<RetryAfterSeconds>,
    authorization_persistence_failure: AuthorizationPersistenceFailure,
    login_finalization_fails: bool,
    finalized_logins: Mutex<Vec<OAuthLoginFinalization>>,
    finalized_failures: Mutex<Vec<OAuthFailureFinalization>>,
}

impl FakeBackend {
    fn new() -> Self {
        Self {
            claim_used: AtomicBool::new(false),
            completion_create_fails: false,
            completion_outcome: OAuthCompletionOutcome::Authenticated,
            rate_limit: None,
            authorization_persistence_failure: AuthorizationPersistenceFailure::None,
            login_finalization_fails: false,
            finalized_logins: Mutex::new(Vec::new()),
            finalized_failures: Mutex::new(Vec::new()),
        }
    }

    fn auth_state(self: &Arc<Self>) -> AuthState {
        AuthState {
            codex_credentials: None,
            secrets: None,
            tasks: None,
            project_setup: None,
            project_settings: None,
            platform_project_settings: None,
            projects: None,
            platform_projects: None,
            plane_connections: None,
            github_connections: None,
            github_discovery: None,
            github_repository: None,
            platform_admin_allowlist_fingerprint: Arc::from("test-fingerprint"),
            user_self_tenancy: None,
            tenant_organizations: None,
            platform_global_administration: None,
            platform_organization_administration: None,
            project_authorization: None,
            platform_project_authorization: None,
            project_roles: None,
            platform_project_roles: None,
            project_projections: None,
            attempts: self.clone(),
            callback_finalizer: self.clone(),
            completions: self.clone(),
            identity_bootstrap: self.clone(),
            authenticated_identities: self.clone(),
            sessions: self.clone(),
            current_session_invalidator: self.clone(),
            rate_limiter: self.clone(),
            provider: self.clone(),
            random: self.clone(),
            callback_url: "http://127.0.0.1:8080/api/v1/auth/github/callback".to_owned(),
            ui_completion_url: "http://127.0.0.1:3000/auth/complete".to_owned(),
            ui_origin: "http://127.0.0.1:3000".to_owned(),
            session_cookie_name: "linex_session".to_owned(),
            session_cookie_secure: false,
            platform_admin_github_ids: Arc::new(BTreeSet::new()),
        }
    }
}

impl OAuthAttemptStore for FakeBackend {
    fn create(
        &self,
        _attempt: OAuthAttemptCreate,
    ) -> BoxFuture<'_, Result<UtcTimestamp, AuthFailure>> {
        let fails = self.authorization_persistence_failure
            == AuthorizationPersistenceFailure::AttemptCreate;
        Box::pin(async move {
            if fails {
                Err(AuthFailure::PersistenceUnavailable)
            } else {
                Ok("2026-09-06T12:10:00Z".parse().unwrap())
            }
        })
    }

    fn claim(
        &self,
        _state_hash: [u8; 32],
        _browser_binding_hash: [u8; 32],
    ) -> BoxFuture<'_, Result<OAuthAttemptClaim, AuthFailure>> {
        let used = self.claim_used.swap(true, Ordering::SeqCst);
        Box::pin(async move {
            if used {
                Err(AuthFailure::InvalidFlow)
            } else {
                Ok(OAuthAttemptClaim {
                    id: OAuthAttemptId::generate(),
                    pkce_verifier: ProtocolSecret::new(vec![b'A'; 43]),
                })
            }
        })
    }
}

impl OAuthCallbackFinalizer for FakeBackend {
    fn finalize_login(
        &self,
        finalization: OAuthLoginFinalization,
    ) -> BoxFuture<'_, Result<SessionRecord, AuthFailure>> {
        let session_id = finalization.session_id;
        let user_id = finalization.user_id;
        self.finalized_logins.lock().unwrap().push(finalization);
        let fails = self.login_finalization_fails;
        Box::pin(async move {
            if fails {
                Err(AuthFailure::PersistenceUnavailable)
            } else {
                Ok(SessionRecord {
                    id: session_id,
                    user_id,
                    inactivity_expires_at: "2026-09-13T12:00:00Z".parse().unwrap(),
                    absolute_expires_at: "2026-10-06T12:00:00Z".parse().unwrap(),
                    cookie_max_age_seconds: 2_592_000,
                })
            }
        })
    }

    fn finalize_failure(
        &self,
        finalization: OAuthFailureFinalization,
    ) -> BoxFuture<'_, Result<(), AuthFailure>> {
        self.finalized_failures.lock().unwrap().push(finalization);
        Box::pin(async { Ok(()) })
    }
}

impl OAuthCompletionStore for FakeBackend {
    fn create(
        &self,
        _verifier_hash: [u8; 32],
        _outcome: OAuthCompletionOutcome,
        _request_id: CorrelationId,
    ) -> BoxFuture<'_, Result<(), AuthFailure>> {
        let fails = self.completion_create_fails;
        Box::pin(async move {
            if fails {
                Err(AuthFailure::PersistenceUnavailable)
            } else {
                Ok(())
            }
        })
    }

    fn consume(
        &self,
        _verifier_hash: [u8; 32],
    ) -> BoxFuture<'_, Result<OAuthCompletion, AuthFailure>> {
        let outcome = self.completion_outcome;
        Box::pin(async move {
            Ok(OAuthCompletion {
                outcome,
                request_id: CorrelationId::generate(),
            })
        })
    }
}

impl IdentityBootstrapRepository for FakeBackend {
    fn resolve_and_refresh(
        &self,
        identity: NormalizedProviderIdentity,
    ) -> BoxFuture<'_, Result<AuthenticatedIdentity, AuthFailure>> {
        Box::pin(async move {
            Ok(AuthenticatedIdentity {
                user_id: UserId::generate(),
                github_user_id: identity.github_user_id,
                login: identity.login.as_str().to_owned(),
                display_name: None,
                verified_email_status: identity.verified_emails.status(),
            })
        })
    }
}

impl AuthenticatedIdentityRepository for FakeBackend {
    fn get_current(
        &self,
        _authenticated: AuthenticatedUserContext,
    ) -> BoxFuture<'_, Result<AuthenticatedIdentity, AuthFailure>> {
        Box::pin(async { Err(AuthFailure::Internal) })
    }
}

impl SessionAuthenticator for FakeBackend {
    fn authenticate_and_renew(
        &self,
        _verifier_hash: SessionVerifierHash,
    ) -> BoxFuture<'_, Result<AuthenticatedSession, SessionFailure>> {
        Box::pin(async { Err(SessionFailure::Invalid) })
    }
}

impl CurrentSessionInvalidator for FakeBackend {
    fn revoke_current(&self, _session_id: SessionId) -> BoxFuture<'_, Result<(), SessionFailure>> {
        Box::pin(async { Err(SessionFailure::Invalid) })
    }
}

impl PreAuthRateLimiter for FakeBackend {
    fn check(
        &self,
        _client_ip: &str,
        _kind: &'static str,
    ) -> BoxFuture<'_, Result<(), AuthFailure>> {
        let rate_limit = self.rate_limit;
        let fails =
            self.authorization_persistence_failure == AuthorizationPersistenceFailure::RateLimit;
        Box::pin(async move {
            if fails {
                return Err(AuthFailure::PersistenceUnavailable);
            }
            rate_limit.map_or(Ok(()), |retry_after| {
                Err(AuthFailure::RateLimited(retry_after))
            })
        })
    }
}

impl ExternalIdentityProvider for FakeBackend {
    fn authorization_url(
        &self,
        _state: &ProtocolSecret,
        _pkce_challenge: &str,
        _callback_url: &str,
    ) -> Result<String, AuthFailure> {
        Ok("https://github.com/login/oauth/authorize?synthetic=1".to_owned())
    }

    fn discover<'a>(
        &'a self,
        _authorization_code: ProtocolSecret,
        _pkce_verifier: ProtocolSecret,
        _callback_url: &'a str,
    ) -> BoxFuture<'a, Result<NormalizedProviderIdentity, AuthFailure>> {
        Box::pin(async {
            Ok(NormalizedProviderIdentity {
                github_user_id: GitHubUserId::new(424_242).unwrap(),
                login: GitHubLogin::new("synthetic-user".to_owned()).unwrap(),
                display_name: None,
                verified_emails: VerifiedEmailSnapshot::new(vec![
                    VerifiedEmail::new("user@example.invalid".to_owned(), true).unwrap(),
                ])
                .unwrap(),
            })
        })
    }
}

impl SecureRandom for FakeBackend {
    fn bytes(&self, length: usize) -> Result<ProtocolSecret, AuthFailure> {
        Ok(ProtocolSecret::new(vec![0xA5; length]))
    }
}

fn app(backend: &Arc<FakeBackend>) -> axum::Router {
    app_with_policy(backend, ProxyPolicy::default())
}

fn app_with_policy(backend: &Arc<FakeBackend>, proxy_policy: ProxyPolicy) -> axum::Router {
    router_with_auth(
        Arc::new(HealthyProbe),
        proxy_policy,
        Some(backend.auth_state()),
    )
}

fn request(method: &str, uri: &str, headers: &[(&str, &str)], body: &str) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = builder.body(Body::from(body.to_owned())).unwrap();
    request.extensions_mut().insert(ConnectInfo(SocketAddr::new(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        43_210,
    )));
    request
}

#[tokio::test]
async fn callback_storage_failure_still_returns_only_the_fixed_clean_redirect() {
    let backend = Arc::new(FakeBackend {
        completion_create_fails: true,
        ..FakeBackend::new()
    });
    let attacker_text = "provider-controlled-reflection-canary";
    let response = app(&backend)
        .oneshot(request(
            "GET",
            &format!(
                "/api/v1/auth/github/callback?code=secret-code&state={STATE}&error_description={attacker_text}"
            ),
            &[],
            "",
        ))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        response.headers().get(header::LOCATION).unwrap(),
        "http://127.0.0.1:3000/auth/complete"
    );
    assert_eq!(
        response.headers().get(header::CACHE_CONTROL).unwrap(),
        "no-store"
    );
    assert_eq!(
        response.headers().get(header::REFERRER_POLICY).unwrap(),
        "no-referrer"
    );
    let cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|value| value.to_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(cookies.len(), 2);
    assert!(cookies[0].starts_with("linex_oauth=;"));
    assert!(cookies[1].starts_with("linex_oauth_completion=;"));
    let body = to_bytes(response.into_body(), 1024).await.unwrap();
    let rendered = String::from_utf8(body.to_vec()).unwrap();
    assert!(rendered.is_empty());
    assert!(!rendered.contains(attacker_text));
    assert!(!rendered.contains("secret-code"));
}

#[tokio::test]
async fn callback_context_failures_cannot_leave_protocol_values_in_the_address_bar() {
    let backend = Arc::new(FakeBackend::new());
    let uri = format!(
        "/api/v1/auth/github/callback?code=secret-code&iss=https%3A%2F%2Fgithub.com%2Flogin%2Foauth&state={STATE}"
    );
    let no_peer = Request::builder()
        .method("GET")
        .uri(&uri)
        .body(Body::empty())
        .unwrap();
    let malformed_forwarding = request(
        "GET",
        &uri,
        &[("forwarded", "for=not-an-ip;proto=https")],
        "",
    );
    for response in [
        app(&backend).oneshot(no_peer).await.unwrap(),
        app_with_policy(
            &backend,
            ProxyPolicy::new(vec!["127.0.0.1/32".parse().unwrap()]),
        )
        .oneshot(malformed_forwarding)
        .await
        .unwrap(),
    ] {
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            response.headers().get(header::LOCATION).unwrap(),
            "http://127.0.0.1:3000/auth/complete"
        );
        let cookies = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .map(|value| value.to_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(cookies.len(), 2);
        assert!(cookies[0].starts_with("linex_oauth=;"));
        assert!(cookies[1].starts_with("linex_oauth_completion=;"));
    }
}

#[tokio::test]
async fn provider_denial_is_atomically_finalized_once_without_reflection() {
    let backend = Arc::new(FakeBackend::new());
    let denial_uri = format!(
        "/api/v1/auth/github/callback?error=access_denied&error_description=attacker-text&error_uri=https%3A%2F%2Fevil.invalid&state={STATE}"
    );
    let callback = || {
        request(
            "GET",
            &denial_uri,
            &[("cookie", &format!("linex_oauth={BINDING}"))],
            "",
        )
    };
    let first = app(&backend).oneshot(callback()).await.unwrap();
    assert_eq!(first.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        first.headers().get(header::LOCATION).unwrap(),
        "http://127.0.0.1:3000/auth/complete"
    );
    assert!(
        first
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .all(|value| !value.to_str().unwrap().contains("linex_session="))
    );

    let replay = app(&backend).oneshot(callback()).await.unwrap();
    assert_eq!(replay.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        replay.headers().get(header::LOCATION).unwrap(),
        "http://127.0.0.1:3000/auth/complete"
    );
    let finalized = backend.finalized_failures.lock().unwrap();
    assert_eq!(finalized.len(), 1);
    assert_eq!(finalized[0].outcome, OAuthCompletionOutcome::ProviderDenied);
}

#[tokio::test]
async fn successful_callback_sets_final_session_only_after_atomic_finalization() {
    for finalization_fails in [false, true] {
        let backend = Arc::new(FakeBackend {
            login_finalization_fails: finalization_fails,
            ..FakeBackend::new()
        });
        let response = app(&backend)
            .oneshot(request(
                "GET",
                &format!("/api/v1/auth/github/callback?code=synthetic-code&state={STATE}"),
                &[("cookie", &format!("linex_oauth={BINDING}"))],
                "",
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            response.headers().get(header::LOCATION).unwrap(),
            "http://127.0.0.1:3000/auth/complete"
        );
        let cookies = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .map(|value| value.to_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(backend.finalized_logins.lock().unwrap().len(), 1);
        assert_eq!(
            cookies
                .iter()
                .filter(|cookie| cookie.starts_with("linex_session="))
                .count(),
            usize::from(!finalization_fails)
        );
        assert_eq!(
            cookies
                .iter()
                .filter(|cookie| {
                    cookie.starts_with("linex_oauth_completion=")
                        && !cookie.starts_with("linex_oauth_completion=;")
                })
                .count(),
            usize::from(!finalization_fails)
        );
    }
}

#[tokio::test]
async fn completion_exposes_verified_email_and_rate_limit_failures_safely() {
    for (outcome, status, code, retry_after) in [
        (
            OAuthCompletionOutcome::EmailVerificationRequired,
            StatusCode::FORBIDDEN,
            "oauth_email_verification_required",
            None,
        ),
        (
            OAuthCompletionOutcome::RateLimited(RetryAfterSeconds::new(29).unwrap()),
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            Some("29"),
        ),
    ] {
        let backend = Arc::new(FakeBackend {
            completion_outcome: outcome,
            ..FakeBackend::new()
        });
        let response = app(&backend)
            .oneshot(request(
                "POST",
                "/api/v1/auth/github/completion",
                &[
                    ("origin", "http://127.0.0.1:3000"),
                    ("x-linex-auth-completion", "1"),
                    ("cookie", &format!("linex_oauth_completion={BINDING}")),
                ],
                "",
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), status);
        assert_eq!(
            response
                .headers()
                .get(header::RETRY_AFTER)
                .map(|value| value.to_str().unwrap()),
            retry_after
        );
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["error"]["code"], code);
        assert!(value["error"]["request_id"].as_str().is_some());
    }
}

#[tokio::test]
async fn authenticated_completion_rejects_and_clears_a_confirmed_invalid_session() {
    let backend = Arc::new(FakeBackend::new());
    let response = app(&backend)
        .oneshot(request(
            "POST",
            "/api/v1/auth/github/completion",
            &[
                ("origin", "http://127.0.0.1:3000"),
                ("x-linex-auth-completion", "1"),
                (
                    "cookie",
                    &format!("linex_oauth_completion={BINDING}; linex_session={BINDING}"),
                ),
            ],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let cookies = response
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|value| value.to_str().unwrap())
        .collect::<Vec<_>>();
    assert!(
        cookies
            .iter()
            .any(|value| value.starts_with("linex_session=;"))
    );
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["error"]["code"], "authentication_required");
}

#[tokio::test]
async fn authorization_rate_limit_has_retry_metadata_and_exact_cors_origin() {
    let backend = Arc::new(FakeBackend {
        rate_limit: Some(RetryAfterSeconds::new(23).unwrap()),
        ..FakeBackend::new()
    });
    let response = app(&backend)
        .oneshot(request(
            "POST",
            "/api/v1/auth/github/authorizations",
            &[
                ("origin", "http://127.0.0.1:3000"),
                ("content-type", "application/json"),
            ],
            "{}",
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(response.headers().get(header::RETRY_AFTER).unwrap(), "23");
    assert_eq!(
        response
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .unwrap(),
        "http://127.0.0.1:3000"
    );
    let exposed = response
        .headers()
        .get(header::ACCESS_CONTROL_EXPOSE_HEADERS)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(exposed.contains("retry-after"));
    assert!(exposed.contains("x-request-id"));

    let duplicate_origin = app(&Arc::new(FakeBackend::new()))
        .oneshot(request(
            "POST",
            "/api/v1/auth/github/authorizations",
            &[
                ("origin", "http://127.0.0.1:3000"),
                ("origin", "http://127.0.0.1:3000"),
                ("content-type", "application/json"),
            ],
            "{}",
        ))
        .await
        .unwrap();
    assert_eq!(duplicate_origin.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn authorization_start_persistence_failures_are_safe_service_unavailable_responses() {
    for backend in [
        Arc::new(FakeBackend {
            authorization_persistence_failure: AuthorizationPersistenceFailure::RateLimit,
            ..FakeBackend::new()
        }),
        Arc::new(FakeBackend {
            authorization_persistence_failure: AuthorizationPersistenceFailure::AttemptCreate,
            ..FakeBackend::new()
        }),
    ] {
        let response = app(&backend)
            .oneshot(request(
                "POST",
                "/api/v1/auth/github/authorizations",
                &[
                    ("origin", "http://127.0.0.1:3000"),
                    ("content-type", "application/json"),
                ],
                "{}",
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(response.headers().get(header::RETRY_AFTER).is_none());
        assert!(response.headers().get(header::SET_COOKIE).is_none());
        let request_id = response
            .headers()
            .get("x-request-id")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        let body = to_bytes(response.into_body(), 4096).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["error"]["code"], "service_unavailable");
        assert_eq!(value["error"]["request_id"], request_id);
    }
}
