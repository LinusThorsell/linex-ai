use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    body::Body,
    extract::State,
    http::{HeaderMap, HeaderValue, Response, StatusCode, header},
    response::IntoResponse,
    routing::{get, post},
};
use linex_application::{AuthFailure, ExternalIdentityProvider, ProtocolSecret};
use linex_provider_github::{GitHubOAuthAdapter, GitHubOAuthEndpoints};
use tokio::sync::Mutex;
use url::Url;

#[derive(Clone, Copy, Debug)]
enum Scenario {
    Success,
    UnverifiedEmailTokenSuccess,
    UnverifiedEmailTokenFailure,
    UnknownTokenErrorSuccess,
    UnknownTokenErrorFailure,
    MissingScope,
    ExcessScope,
    WrongContentType,
    Redirect,
    Oversized,
    MalformedIdentity,
    NoVerifiedEmail,
    ContradictoryEmail,
    MissingScopeHeader,
    ExcessScopeHeader,
    Timeout,
}

#[derive(Clone)]
struct FakeState {
    scenario: Scenario,
    token_calls: Arc<Mutex<usize>>,
}

async fn token(State(state): State<FakeState>, body: String) -> Response<Body> {
    *state.token_calls.lock().await += 1;
    let values =
        url::form_urlencoded::parse(body.as_bytes()).collect::<std::collections::BTreeMap<_, _>>();
    let valid = values.get("client_id").map(AsRef::as_ref) == Some("fake-client")
        && values.get("client_secret").map(AsRef::as_ref) == Some("fake-secret")
        && values.get("code").map(AsRef::as_ref) == Some("fake-code")
        && values.get("code_verifier").map(AsRef::as_ref)
            == Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")
        && values.get("redirect_uri").map(AsRef::as_ref) == Some("http://127.0.0.1/callback");
    if !valid {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if matches!(state.scenario, Scenario::Timeout) {
        tokio::time::sleep(Duration::from_secs(11)).await;
    }
    match state.scenario {
        Scenario::UnverifiedEmailTokenSuccess | Scenario::UnknownTokenErrorSuccess => (
            [(header::CONTENT_TYPE, "application/json")],
            if matches!(state.scenario, Scenario::UnverifiedEmailTokenSuccess) {
                "{\"error\":\"unverified_user_email\"}"
            } else {
                "{\"error\":\"synthetic_unknown_error\"}"
            },
        )
            .into_response(),
        Scenario::UnverifiedEmailTokenFailure | Scenario::UnknownTokenErrorFailure => (
            StatusCode::BAD_REQUEST,
            [(header::CONTENT_TYPE, "application/json")],
            if matches!(state.scenario, Scenario::UnverifiedEmailTokenFailure) {
                "{\"error\":\"unverified_user_email\"}"
            } else {
                "{\"error\":\"synthetic_unknown_error\"}"
            },
        )
            .into_response(),
        Scenario::WrongContentType => {
            ([(header::CONTENT_TYPE, "text/plain")], "not-json").into_response()
        }
        Scenario::Redirect => (
            StatusCode::FOUND,
            [(header::LOCATION, "http://127.0.0.1/credential-sink")],
        )
            .into_response(),
        Scenario::Oversized => (
            [(header::CONTENT_TYPE, "application/json")],
            format!("{{\"padding\":\"{}\"}}", "x".repeat(70 * 1024)),
        )
            .into_response(),
        _ => {
            let scopes = match state.scenario {
                Scenario::MissingScope => "read:user",
                Scenario::ExcessScope => "read:user,user:email,repo",
                _ => "user:email,read:user",
            };
            (
                [(header::CONTENT_TYPE, "application/json")],
                format!(
                    "{{\"access_token\":\"fake-access-value\",\"scope\":\"{scopes}\",\"token_type\":\"bearer\"}}"
                ),
            )
                .into_response()
        }
    }
}

async fn user(State(state): State<FakeState>, headers: HeaderMap) -> Response<Body> {
    if !valid_api_headers(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let mut response = if matches!(state.scenario, Scenario::MalformedIdentity) {
        (
            [(header::CONTENT_TYPE, "application/json")],
            "{\"id\":0,\"login\":\"fake-login\",\"name\":null}",
        )
            .into_response()
    } else {
        (
            [(header::CONTENT_TYPE, "application/json")],
            "{\"id\":424242,\"login\":\"fake-login\",\"name\":\"Fake Person\"}",
        )
            .into_response()
    };
    if !matches!(state.scenario, Scenario::MissingScopeHeader) {
        response.headers_mut().insert(
            "x-oauth-scopes",
            if matches!(state.scenario, Scenario::ExcessScopeHeader) {
                HeaderValue::from_static("read:user, user:email, repo")
            } else {
                HeaderValue::from_static("read:user, user:email")
            },
        );
    }
    response
}

async fn emails(State(state): State<FakeState>, headers: HeaderMap) -> Response<Body> {
    if !valid_api_headers(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let body = match state.scenario {
        Scenario::NoVerifiedEmail => {
            "[{\"email\":\"ignored@example.invalid\",\"verified\":false,\"primary\":true}]"
        }
        Scenario::ContradictoryEmail => {
            "[{\"email\":\"same@example.invalid\",\"verified\":true,\"primary\":true},{\"email\":\"SAME@example.invalid\",\"verified\":true,\"primary\":false}]"
        }
        _ => {
            "[{\"email\":\"Fake.User@EXAMPLE.invalid\",\"verified\":true,\"primary\":true},{\"email\":\"ignored@example.invalid\",\"verified\":false,\"primary\":false}]"
        }
    };
    let mut response = ([(header::CONTENT_TYPE, "application/json")], body).into_response();
    response.headers_mut().insert(
        "x-oauth-scopes",
        HeaderValue::from_static("user:email, read:user"),
    );
    response
}

fn valid_api_headers(headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        == Some("Bearer fake-access-value")
        && headers
            .get("x-github-api-version")
            .and_then(|value| value.to_str().ok())
            == Some("2026-03-10")
        && headers
            .get(header::ACCEPT)
            .and_then(|value| value.to_str().ok())
            == Some("application/vnd.github+json")
}

async fn adapter(scenario: Scenario) -> (GitHubOAuthAdapter, tokio::task::JoinHandle<()>) {
    let state = FakeState {
        scenario,
        token_calls: Arc::new(Mutex::new(0)),
    };
    let app = Router::new()
        .route("/token", post(token))
        .route("/user", get(user))
        .route("/user/emails", get(emails))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let base = Url::parse(&format!("http://{address}/")).unwrap();
    let endpoints = GitHubOAuthEndpoints::non_production(
        base.join("authorize").unwrap(),
        base.join("token").unwrap(),
        base,
    )
    .unwrap();
    (
        GitHubOAuthAdapter::new(
            "fake-client".to_owned(),
            "fake-secret".to_owned(),
            "2026-03-10".to_owned(),
            endpoints,
        )
        .unwrap(),
        task,
    )
}

fn secret(value: &str) -> ProtocolSecret {
    ProtocolSecret::new(value.as_bytes().to_vec())
}

#[tokio::test]
async fn exact_authorization_and_discovery_contract_succeeds() {
    let (adapter, task) = adapter(Scenario::Success).await;
    let authorization = adapter
        .authorization_url(
            &secret("BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB"),
            "CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC",
            "http://127.0.0.1/callback",
        )
        .unwrap();
    let url = Url::parse(&authorization).unwrap();
    let query = url
        .query_pairs()
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(query.len(), 6);
    assert_eq!(query.get("scope").unwrap(), "read:user user:email");
    assert_eq!(query.get("code_challenge_method").unwrap(), "S256");
    assert!(!authorization.contains("repo"));

    let identity = adapter
        .discover(
            secret("fake-code"),
            secret("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
            "http://127.0.0.1/callback",
        )
        .await
        .unwrap();
    assert_eq!(identity.github_user_id.get(), 424_242);
    assert_eq!(identity.login.as_str(), "fake-login");
    assert_eq!(identity.verified_emails.emails().len(), 1);
    assert_eq!(
        identity.verified_emails.emails()[0].normalized(),
        "fake.user@example.invalid"
    );
    assert!(!format!("{identity:?}").contains("Fake.User@"));
    task.abort();
}

#[tokio::test]
async fn missing_and_excess_scopes_fail_before_profile_discovery() {
    for scenario in [Scenario::MissingScope, Scenario::ExcessScope] {
        let (adapter, task) = adapter(scenario).await;
        let result = adapter
            .discover(
                secret("fake-code"),
                secret("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
                "http://127.0.0.1/callback",
            )
            .await;
        assert!(matches!(result, Err(AuthFailure::InvalidScope)));
        task.abort();
    }
}

#[tokio::test]
async fn missing_or_excess_actual_scope_headers_fail_closed() {
    for scenario in [Scenario::MissingScopeHeader, Scenario::ExcessScopeHeader] {
        let (adapter, task) = adapter(scenario).await;
        let result = adapter
            .discover(
                secret("fake-code"),
                secret("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
                "http://127.0.0.1/callback",
            )
            .await;
        assert!(matches!(result, Err(AuthFailure::InvalidScope)));
        task.abort();
    }
}

#[tokio::test]
async fn hostile_provider_responses_fail_safely_without_redirect_following() {
    for scenario in [
        Scenario::WrongContentType,
        Scenario::Redirect,
        Scenario::Oversized,
        Scenario::MalformedIdentity,
        Scenario::ContradictoryEmail,
    ] {
        let (adapter, task) = adapter(scenario).await;
        let result = adapter
            .discover(
                secret("fake-code"),
                secret("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
                "http://127.0.0.1/callback",
            )
            .await;
        assert!(matches!(
            result,
            Err(AuthFailure::InvalidProviderResponse | AuthFailure::ProviderUnavailable)
        ));
        task.abort();
    }
}

#[tokio::test]
async fn verified_token_with_a_later_empty_email_snapshot_remains_ineligible() {
    let (adapter, task) = adapter(Scenario::NoVerifiedEmail).await;
    let identity = adapter
        .discover(
            secret("fake-code"),
            secret("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
            "http://127.0.0.1/callback",
        )
        .await
        .unwrap();
    assert!(identity.verified_emails.emails().is_empty());
    task.abort();
}

#[tokio::test]
async fn github_unverified_primary_email_token_error_is_preserved_for_any_http_status() {
    for scenario in [
        Scenario::UnverifiedEmailTokenSuccess,
        Scenario::UnverifiedEmailTokenFailure,
    ] {
        let (adapter, task) = adapter(scenario).await;
        let result = adapter
            .discover(
                secret("fake-code"),
                secret("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
                "http://127.0.0.1/callback",
            )
            .await;
        assert_eq!(result.unwrap_err(), AuthFailure::EmailVerificationRequired);
        task.abort();
    }
}

#[tokio::test]
async fn unknown_token_errors_do_not_become_user_actionable_email_failures() {
    for (scenario, expected) in [
        (
            Scenario::UnknownTokenErrorSuccess,
            AuthFailure::InvalidProviderResponse,
        ),
        (
            Scenario::UnknownTokenErrorFailure,
            AuthFailure::ProviderUnavailable,
        ),
    ] {
        let (adapter, task) = adapter(scenario).await;
        let result = adapter
            .discover(
                secret("fake-code"),
                secret("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
                "http://127.0.0.1/callback",
            )
            .await;
        assert_eq!(result.unwrap_err(), expected);
        task.abort();
    }
}

#[tokio::test]
async fn ambient_proxy_is_ignored_by_provider_clients() {
    const CHILD: &str = "LINEX_OAUTH_PROXY_REGRESSION_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "ambient_proxy_is_ignored_by_provider_clients",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("HTTP_PROXY", "http://127.0.0.1:9")
            .env("HTTPS_PROXY", "http://127.0.0.1:9")
            .env("ALL_PROXY", "http://127.0.0.1:9")
            .env("http_proxy", "http://127.0.0.1:9")
            .env("https_proxy", "http://127.0.0.1:9")
            .env("all_proxy", "http://127.0.0.1:9")
            .env_remove("NO_PROXY")
            .env_remove("no_proxy")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "proxy-isolation child failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }

    let (adapter, task) = adapter(Scenario::Success).await;
    let identity = adapter
        .discover(
            secret("fake-code"),
            secret("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
            "http://127.0.0.1/callback",
        )
        .await
        .unwrap();
    assert_eq!(identity.github_user_id.get(), 424_242);
    task.abort();
}

#[tokio::test]
async fn provider_timeout_maps_to_a_value_free_failure() {
    let (adapter, task) = adapter(Scenario::Timeout).await;
    let result = adapter
        .discover(
            secret("fake-code"),
            secret("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
            "http://127.0.0.1/callback",
        )
        .await;
    assert_eq!(result.unwrap_err(), AuthFailure::ProviderUnavailable);
    task.abort();
}

#[test]
fn production_endpoints_and_debug_output_are_fixed_and_secret_free() {
    let adapter = GitHubOAuthAdapter::new(
        "fake-client".to_owned(),
        "fake-secret-never-print".to_owned(),
        "2026-03-10".to_owned(),
        GitHubOAuthEndpoints::github_com(),
    )
    .unwrap();
    let debug = format!("{adapter:?}");
    assert!(debug.contains("https://github.com/login/oauth/authorize"));
    assert!(debug.contains("https://api.github.com/"));
    assert!(!debug.contains("fake-secret-never-print"));
}
