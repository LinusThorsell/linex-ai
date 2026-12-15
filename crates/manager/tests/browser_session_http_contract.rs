use std::{
    collections::BTreeSet,
    future::Future,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use axum::{
    body::{Body, to_bytes},
    extract::ConnectInfo,
    http::{Request, StatusCode, header},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use linex_application::{
    AddProjectRoleCommand, AdminProjectAuthorityFacts, AuthFailure, AuthenticatedIdentity,
    AuthenticatedIdentityRepository, AuthenticatedSession, AuthenticatedUserContext,
    AuthorizationGrant, BoxFuture, CsrfToken, CurrentSessionInvalidator,
    DeveloperProjectProjection, ExternalIdentityProvider, IdentityBootstrapRepository,
    ListProjectRoleAssignments, ManageProjectRoleAssignments, NormalizedProviderIdentity,
    OAuthAttemptClaim, OAuthAttemptCreate, OAuthAttemptStore, OAuthCallbackFinalizer,
    OAuthCompletion, OAuthCompletionOutcome, OAuthCompletionStore, OAuthFailureFinalization,
    OAuthLoginFinalization, Page, PlatformProjectAuthorizationRepository,
    PlatformProjectRoleRepository, PreAuthRateLimiter, ProjectAuthorityFacts,
    ProjectAuthorityFactsFactory, ProjectAuthorizationRepository, ProjectProjectionRepository,
    ProjectRoleAssignmentRecord, ProjectRoleCreation, ProjectRolePagePosition,
    ProjectRoleRepository, ProtocolSecret, SecureRandom, SessionAuthenticator, SessionFailure,
    SessionRecord, SessionVerifierHash, TenancyFailure, ViewProjectOperationalStatus,
    ViewProjectSourceContent, ViewerProjectProjection,
};
use linex_domain::{
    AdministrativeReason, CorrelationId, GitHubUserId, MembershipId, OrganizationId,
    OrganizationRole, OrganizationState, ProjectId, ProjectRole, ProjectRoleAssignmentId, Revision,
    SessionId, UserId, UserState, UtcTimestamp, VerifiedEmailStatus,
};
use linex_manager::{
    auth::AuthState,
    http::{
        browser_security::BrowserSecurityPolicy,
        health::{ProbeStatus, ReadinessProbe},
        request_context::ProxyPolicy,
        router_with_auth, router_with_auth_and_security,
    },
};
use tower::ServiceExt as _;

const SESSION_COOKIE_VALUE: &str = "paWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaU";
const UI_ORIGIN: &str = "http://127.0.0.1:3000";

struct HealthyProbe;

impl ReadinessProbe for HealthyProbe {
    fn check(&self) -> Pin<Box<dyn Future<Output = ProbeStatus> + Send + '_>> {
        Box::pin(async { ProbeStatus::Healthy })
    }
}

struct BrowserBackend {
    session_id: SessionId,
    user_id: UserId,
    session_failure: Mutex<Option<SessionFailure>>,
    revocation_failure: Mutex<Option<SessionFailure>>,
    active: AtomicBool,
    admin_allowed: AtomicBool,
    revocations: AtomicUsize,
    project_authority_lookups: AtomicUsize,
    organization_id: OrganizationId,
    project_id: ProjectId,
    membership_id: MembershipId,
    organization_role: Mutex<OrganizationRole>,
    project_role: Mutex<Option<ProjectRole>>,
    assignments: Mutex<Vec<ProjectRoleAssignmentRecord>>,
}

impl BrowserBackend {
    fn new() -> Self {
        Self {
            session_id: SessionId::generate(),
            user_id: UserId::generate(),
            session_failure: Mutex::new(None),
            revocation_failure: Mutex::new(None),
            active: AtomicBool::new(true),
            admin_allowed: AtomicBool::new(false),
            revocations: AtomicUsize::new(0),
            project_authority_lookups: AtomicUsize::new(0),
            organization_id: OrganizationId::generate(),
            project_id: ProjectId::generate(),
            membership_id: MembershipId::generate(),
            organization_role: Mutex::new(OrganizationRole::Owner),
            project_role: Mutex::new(None),
            assignments: Mutex::new(Vec::new()),
        }
    }

    fn csrf_value() -> String {
        URL_SAFE_NO_PAD.encode([0xC3; 32])
    }

    fn auth_state(self: &Arc<Self>, secure: bool) -> AuthState {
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
            project_authorization: Some(self.clone()),
            platform_project_authorization: Some(self.clone()),
            project_roles: Some(self.clone()),
            platform_project_roles: Some(self.clone()),
            project_projections: Some(self.clone()),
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
            ui_origin: UI_ORIGIN.to_owned(),
            session_cookie_name: if secure {
                "__Host-linex_session".to_owned()
            } else {
                "linex_session".to_owned()
            },
            session_cookie_secure: secure,
            platform_admin_github_ids: Arc::new(if self.admin_allowed.load(Ordering::SeqCst) {
                BTreeSet::from([42])
            } else {
                BTreeSet::new()
            }),
        }
    }
}

impl SessionAuthenticator for BrowserBackend {
    fn authenticate_and_renew(
        &self,
        _verifier_hash: SessionVerifierHash,
    ) -> BoxFuture<'_, Result<AuthenticatedSession, SessionFailure>> {
        let failure = *self.session_failure.lock().unwrap();
        let active = self.active.load(Ordering::SeqCst);
        let session_id = self.session_id;
        let user_id = self.user_id;
        Box::pin(async move {
            if let Some(failure) = failure {
                return Err(failure);
            }
            if !active {
                return Err(SessionFailure::Invalid);
            }
            Ok(AuthenticatedSession {
                id: session_id,
                user_id,
                inactivity_expires_at: "2026-09-13T12:00:00Z".parse().unwrap(),
                absolute_expires_at: "2026-10-06T12:00:00Z".parse().unwrap(),
                csrf_token: CsrfToken::new([0xC3; 32]),
                renewed: false,
            })
        })
    }
}

impl CurrentSessionInvalidator for BrowserBackend {
    fn revoke_current(&self, session_id: SessionId) -> BoxFuture<'_, Result<(), SessionFailure>> {
        let failure = *self.revocation_failure.lock().unwrap();
        let expected = self.session_id;
        let was_active = self.active.swap(false, Ordering::SeqCst);
        if failure.is_some() {
            self.active.store(was_active, Ordering::SeqCst);
        }
        if failure.is_none() && was_active && session_id == expected {
            self.revocations.fetch_add(1, Ordering::SeqCst);
        }
        Box::pin(async move {
            if let Some(failure) = failure {
                return Err(failure);
            }
            if !was_active || session_id != expected {
                return Err(SessionFailure::Invalid);
            }
            Ok(())
        })
    }
}

impl IdentityBootstrapRepository for BrowserBackend {
    fn resolve_and_refresh(
        &self,
        _identity: NormalizedProviderIdentity,
    ) -> BoxFuture<'_, Result<AuthenticatedIdentity, AuthFailure>> {
        Box::pin(async { Err(AuthFailure::Internal) })
    }
}

impl AuthenticatedIdentityRepository for BrowserBackend {
    fn get_current(
        &self,
        authenticated: AuthenticatedUserContext,
    ) -> BoxFuture<'_, Result<AuthenticatedIdentity, AuthFailure>> {
        let user_id = authenticated.user_id();
        Box::pin(async move {
            Ok(AuthenticatedIdentity {
                user_id,
                github_user_id: GitHubUserId::new(42).unwrap(),
                login: "browser-user".to_owned(),
                display_name: Some("Browser User".to_owned()),
                verified_email_status: VerifiedEmailStatus::Available,
            })
        })
    }
}

impl ProjectAuthorizationRepository for BrowserBackend {
    fn project_authority<'a>(
        &'a self,
        authenticated: linex_application::AuthenticatedUserContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<ProjectAuthorityFacts, TenancyFailure>> {
        self.project_authority_lookups
            .fetch_add(1, Ordering::SeqCst);
        let result = if project_id != self.project_id || authenticated.user_id() != self.user_id {
            Err(TenancyFailure::NotFound)
        } else {
            let organization_role = *self.organization_role.lock().unwrap();
            let project_role = *self.project_role.lock().unwrap();
            Ok(factory.project(
                self.user_id,
                UserState::Active,
                Revision::new(1).unwrap(),
                self.organization_id,
                OrganizationState::Active,
                Revision::new(1).unwrap(),
                self.membership_id,
                organization_role,
                Revision::new(1).unwrap(),
                self.project_id,
                project_role.map(|role| {
                    (
                        ProjectRoleAssignmentId::generate(),
                        role,
                        Revision::new(1).unwrap(),
                    )
                }),
                "2026-09-07T12:00:00Z".parse().unwrap(),
            ))
        };
        Box::pin(async move { result })
    }

    fn recheck_project_authority<'a>(
        &'a self,
        authenticated: linex_application::AuthenticatedUserContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<ProjectAuthorityFacts, TenancyFailure>> {
        self.project_authority(authenticated, project_id, factory)
    }
}

impl PlatformProjectAuthorizationRepository for BrowserBackend {
    fn admin_project_authority<'a>(
        &'a self,
        admin: linex_application::PlatformAdminContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<AdminProjectAuthorityFacts, TenancyFailure>> {
        self.project_authority_lookups
            .fetch_add(1, Ordering::SeqCst);
        let correctly_scoped = matches!(
            admin.scope(),
            linex_application::PlatformScope::Organization(id) if id == self.organization_id
        );
        let result = if project_id != self.project_id || !correctly_scoped {
            Err(TenancyFailure::NotFound)
        } else {
            Ok(factory.administrator(
                self.user_id,
                UserState::Active,
                Revision::new(1).unwrap(),
                self.organization_id,
                OrganizationState::Active,
                Revision::new(1).unwrap(),
                self.project_id,
                "2026-09-07T12:00:00Z".parse().unwrap(),
            ))
        };
        Box::pin(async move { result })
    }

    fn recheck_admin_project_authority<'a>(
        &'a self,
        admin: linex_application::PlatformAdminContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<AdminProjectAuthorityFacts, TenancyFailure>> {
        self.admin_project_authority(admin, project_id, factory)
    }
}

impl ProjectRoleRepository for BrowserBackend {
    fn list_project_roles(
        &self,
        _grant: AuthorizationGrant<ListProjectRoleAssignments>,
        _after: Option<ProjectRolePagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectRoleAssignmentRecord>, TenancyFailure>> {
        let assignments = self.assignments.lock().unwrap().clone();
        let has_more = assignments.len() > usize::from(limit);
        let items = assignments.into_iter().take(usize::from(limit)).collect();
        Box::pin(async move { Ok(Page { items, has_more }) })
    }

    fn add_project_role(
        &self,
        _grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        command: AddProjectRoleCommand,
    ) -> BoxFuture<'_, Result<ProjectRoleCreation, TenancyFailure>> {
        let timestamp = "2026-09-07T12:00:00Z".parse().unwrap();
        let assignment = ProjectRoleAssignmentRecord {
            id: command.assignment_id,
            organization_id: self.organization_id,
            project_id: self.project_id,
            organization_membership_id: command.membership_id,
            user_id: UserId::generate(),
            github_login: "assigned-user".to_owned(),
            display_name: Some("Assigned User".to_owned()),
            role: command.role,
            revision: Revision::new(1).unwrap(),
            created_at: timestamp,
            updated_at: timestamp,
        };
        self.assignments.lock().unwrap().push(assignment.clone());
        Box::pin(async move {
            Ok(ProjectRoleCreation {
                assignment,
                replayed: false,
            })
        })
    }

    fn change_project_role(
        &self,
        _grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
        role: ProjectRole,
    ) -> BoxFuture<'_, Result<ProjectRoleAssignmentRecord, TenancyFailure>> {
        let result = self
            .assignments
            .lock()
            .unwrap()
            .iter_mut()
            .find(|assignment| assignment.id == assignment_id)
            .ok_or(TenancyFailure::NotFound)
            .and_then(|assignment| {
                if assignment.revision != expected {
                    return Err(TenancyFailure::RevisionConflict);
                }
                assignment.role = role;
                assignment.revision = Revision::new(expected.get() + 1).unwrap();
                Ok(assignment.clone())
            });
        Box::pin(async move { result })
    }

    fn remove_project_role(
        &self,
        _grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        let mut assignments = self.assignments.lock().unwrap();
        let result = assignments
            .iter()
            .position(|assignment| assignment.id == assignment_id)
            .ok_or(TenancyFailure::NotFound)
            .and_then(|index| {
                if assignments[index].revision != expected {
                    return Err(TenancyFailure::RevisionConflict);
                }
                assignments.remove(index);
                Ok(())
            });
        Box::pin(async move { result })
    }
}

impl PlatformProjectRoleRepository for BrowserBackend {
    fn list_project_roles_as_admin(
        &self,
        grant: AuthorizationGrant<ListProjectRoleAssignments>,
        _reason: &AdministrativeReason,
        after: Option<ProjectRolePagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectRoleAssignmentRecord>, TenancyFailure>> {
        ProjectRoleRepository::list_project_roles(self, grant, after, limit)
    }

    fn add_project_role_as_admin(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        _reason: &AdministrativeReason,
        command: AddProjectRoleCommand,
    ) -> BoxFuture<'_, Result<ProjectRoleCreation, TenancyFailure>> {
        ProjectRoleRepository::add_project_role(self, grant, command)
    }

    fn change_project_role_as_admin(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        _reason: &AdministrativeReason,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
        role: ProjectRole,
    ) -> BoxFuture<'_, Result<ProjectRoleAssignmentRecord, TenancyFailure>> {
        ProjectRoleRepository::change_project_role(self, grant, assignment_id, expected, role)
    }

    fn remove_project_role_as_admin(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        _reason: &AdministrativeReason,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        ProjectRoleRepository::remove_project_role(self, grant, assignment_id, expected)
    }
}

impl ProjectProjectionRepository for BrowserBackend {
    fn viewer_project(
        &self,
        grant: AuthorizationGrant<ViewProjectOperationalStatus>,
    ) -> BoxFuture<'_, Result<ViewerProjectProjection, TenancyFailure>> {
        let result = grant
            .scope()
            .project_id()
            .filter(|id| *id == self.project_id)
            .map(|project_id| ViewerProjectProjection {
                project_id,
                name: linex_domain::ProjectName::new("Project fixture").unwrap(),
                lifecycle: linex_domain::ProjectLifecycle::Draft,
                revision: linex_domain::Revision::new(1).unwrap(),
                created_at: "2026-09-07T12:00:00Z".parse().unwrap(),
            })
            .ok_or(TenancyFailure::NotFound);
        Box::pin(async move { result })
    }

    fn developer_project(
        &self,
        grant: AuthorizationGrant<ViewProjectSourceContent>,
    ) -> BoxFuture<'_, Result<DeveloperProjectProjection, TenancyFailure>> {
        let result = grant
            .scope()
            .project_id()
            .filter(|id| *id == self.project_id)
            .map(|project_id| DeveloperProjectProjection {
                project_id,
                created_at: "2026-09-07T12:00:00Z".parse().unwrap(),
            })
            .ok_or(TenancyFailure::NotFound);
        Box::pin(async move { result })
    }
}

impl OAuthAttemptStore for BrowserBackend {
    fn create(
        &self,
        _attempt: OAuthAttemptCreate,
    ) -> BoxFuture<'_, Result<UtcTimestamp, AuthFailure>> {
        Box::pin(async { Err(AuthFailure::Internal) })
    }

    fn claim(
        &self,
        _state_hash: [u8; 32],
        _browser_binding_hash: [u8; 32],
    ) -> BoxFuture<'_, Result<OAuthAttemptClaim, AuthFailure>> {
        Box::pin(async { Err(AuthFailure::InvalidFlow) })
    }
}

impl OAuthCallbackFinalizer for BrowserBackend {
    fn finalize_login(
        &self,
        _finalization: OAuthLoginFinalization,
    ) -> BoxFuture<'_, Result<SessionRecord, AuthFailure>> {
        Box::pin(async { Err(AuthFailure::Internal) })
    }

    fn finalize_failure(
        &self,
        _finalization: OAuthFailureFinalization,
    ) -> BoxFuture<'_, Result<(), AuthFailure>> {
        Box::pin(async { Err(AuthFailure::Internal) })
    }
}

impl OAuthCompletionStore for BrowserBackend {
    fn create(
        &self,
        _verifier_hash: [u8; 32],
        _outcome: OAuthCompletionOutcome,
        _request_id: CorrelationId,
    ) -> BoxFuture<'_, Result<(), AuthFailure>> {
        Box::pin(async { Err(AuthFailure::Internal) })
    }

    fn consume(
        &self,
        _verifier_hash: [u8; 32],
    ) -> BoxFuture<'_, Result<OAuthCompletion, AuthFailure>> {
        Box::pin(async { Err(AuthFailure::InvalidFlow) })
    }
}

impl PreAuthRateLimiter for BrowserBackend {
    fn check(
        &self,
        _client_ip: &str,
        _kind: &'static str,
    ) -> BoxFuture<'_, Result<(), AuthFailure>> {
        Box::pin(async { Ok(()) })
    }
}

impl ExternalIdentityProvider for BrowserBackend {
    fn authorization_url(
        &self,
        _state: &ProtocolSecret,
        _pkce_challenge: &str,
        _callback_url: &str,
    ) -> Result<String, AuthFailure> {
        Err(AuthFailure::Internal)
    }

    fn discover<'a>(
        &'a self,
        _authorization_code: ProtocolSecret,
        _pkce_verifier: ProtocolSecret,
        _callback_url: &'a str,
    ) -> BoxFuture<'a, Result<NormalizedProviderIdentity, AuthFailure>> {
        Box::pin(async { Err(AuthFailure::Internal) })
    }
}

impl SecureRandom for BrowserBackend {
    fn bytes(&self, _length: usize) -> Result<ProtocolSecret, AuthFailure> {
        Err(AuthFailure::Internal)
    }
}

fn app(backend: &Arc<BrowserBackend>) -> axum::Router {
    router_with_auth(
        Arc::new(HealthyProbe),
        ProxyPolicy::default(),
        Some(backend.auth_state(false)),
    )
}

fn production_app(backend: &Arc<BrowserBackend>) -> axum::Router {
    router_with_auth_and_security(
        Arc::new(HealthyProbe),
        ProxyPolicy::default(),
        Some(backend.auth_state(true)),
        BrowserSecurityPolicy::production(),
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

fn session_cookie_header(secure: bool) -> String {
    format!(
        "{}={SESSION_COOKIE_VALUE}",
        if secure {
            "__Host-linex_session"
        } else {
            "linex_session"
        }
    )
}

async fn error_code(response: axum::response::Response) -> String {
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    value["error"]["code"].as_str().unwrap().to_owned()
}

async fn assert_stable_api_error(
    response: axum::response::Response,
    status: StatusCode,
    code: &str,
) {
    assert_eq!(response.status(), status);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    let request_id = response.headers()["x-request-id"]
        .to_str()
        .unwrap()
        .to_owned();
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value.as_object().unwrap().len(), 1);
    assert_eq!(value["error"]["code"], code);
    assert_eq!(value["error"]["request_id"], request_id);
}

async fn assert_csrf_rejected(
    backend: &Arc<BrowserBackend>,
    method: &str,
    headers: &[(&str, &str)],
) {
    let response = app(backend)
        .oneshot(request(method, "/api/v1/auth/logout", headers, "{}"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(response).await, "csrf_validation_failed");
}

#[tokio::test]
async fn authenticated_reads_reuse_one_authoritative_boundary_and_return_csrf_no_store() {
    let backend = Arc::new(BrowserBackend::new());
    let cookie = session_cookie_header(false);
    let me = app(&backend)
        .oneshot(request("GET", "/api/v1/me", &[("cookie", &cookie)], ""))
        .await
        .unwrap();
    assert_eq!(me.status(), StatusCode::OK);

    let csrf = app(&backend)
        .oneshot(request(
            "GET",
            "/api/v1/auth/csrf-token",
            &[("cookie", &cookie)],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(csrf.status(), StatusCode::OK);
    assert_eq!(csrf.headers()[header::CACHE_CONTROL], "no-store");
    let body = to_bytes(csrf.into_body(), 4096).await.unwrap();
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["csrf_token"], BrowserBackend::csrf_value());
}

#[tokio::test]
async fn organization_extractor_failures_use_stable_non_enumerating_envelopes() {
    let backend = Arc::new(BrowserBackend::new());
    let cookie = session_cookie_header(false);

    for uri in [
        "/api/v1/me/organizations?limit=abc",
        "/api/v1/me/organizations?limit=1&limit=2",
        "/api/v1/me/organizations?offset=1",
    ] {
        let response = app(&backend)
            .oneshot(request("GET", uri, &[("cookie", &cookie)], ""))
            .await
            .unwrap();
        assert_stable_api_error(response, StatusCode::BAD_REQUEST, "invalid_request").await;
    }

    for uri in [
        "/api/v1/organizations/%FF",
        "/api/v1/organizations/%FF/members",
        "/api/v1/admin/users/%FF",
    ] {
        let response = app(&backend)
            .oneshot(request("GET", uri, &[("cookie", &cookie)], ""))
            .await
            .unwrap();
        assert_stable_api_error(response, StatusCode::NOT_FOUND, "not_found").await;
    }
}

#[tokio::test]
async fn invalid_and_malformed_sessions_clear_but_missing_and_outage_sessions_do_not() {
    let backend = Arc::new(BrowserBackend::new());
    *backend.session_failure.lock().unwrap() = Some(SessionFailure::Invalid);
    let invalid_cookie = session_cookie_header(false);
    let invalid = app(&backend)
        .oneshot(request(
            "GET",
            "/api/v1/me",
            &[("cookie", &invalid_cookie)],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(invalid.status(), StatusCode::UNAUTHORIZED);
    assert!(
        invalid.headers()[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .contains("Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT")
    );

    *backend.session_failure.lock().unwrap() = Some(SessionFailure::Unavailable);
    let unavailable = app(&backend)
        .oneshot(request(
            "GET",
            "/api/v1/me",
            &[("cookie", &invalid_cookie)],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(unavailable.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(unavailable.headers().get(header::SET_COOKIE).is_none());
    assert_eq!(error_code(unavailable).await, "service_unavailable");

    *backend.session_failure.lock().unwrap() = None;
    let missing = app(&backend)
        .oneshot(request("GET", "/api/v1/me", &[], ""))
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);
    assert!(missing.headers().get(header::SET_COOKIE).is_none());

    for malformed in [
        "linex_session=short".to_owned(),
        format!("linex_session={SESSION_COOKIE_VALUE}; linex_session={SESSION_COOKIE_VALUE}"),
        format!("other={}", "a".repeat(8 * 1024)),
    ] {
        let response = app(&backend)
            .oneshot(request("GET", "/api/v1/me", &[("cookie", &malformed)], ""))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(response.headers().get(header::SET_COOKIE).is_some());
    }
}

#[tokio::test]
async fn csrf_attack_shapes_share_one_non_oracular_failure() {
    let backend = Arc::new(BrowserBackend::new());
    let cookie = session_cookie_header(false);
    let csrf = BrowserBackend::csrf_value();
    let other_session_csrf = URL_SAFE_NO_PAD.encode([0xD4; 32]);
    let attacks: Vec<Vec<(&str, String)>> = vec![
        vec![
            ("cookie", cookie.clone()),
            ("origin", UI_ORIGIN.to_owned()),
            ("content-type", "application/json".to_owned()),
        ],
        vec![
            ("cookie", cookie.clone()),
            ("origin", UI_ORIGIN.to_owned()),
            ("content-type", "application/json".to_owned()),
            ("x-csrf-token", other_session_csrf),
        ],
        vec![
            ("cookie", cookie.clone()),
            ("origin", "https://hostile.invalid".to_owned()),
            ("content-type", "application/json".to_owned()),
            ("x-csrf-token", csrf.clone()),
        ],
        vec![
            ("cookie", cookie.clone()),
            ("origin", "null".to_owned()),
            ("content-type", "application/json".to_owned()),
            ("x-csrf-token", csrf.clone()),
        ],
        vec![
            ("cookie", cookie.clone()),
            ("content-type", "application/json".to_owned()),
            ("x-csrf-token", csrf.clone()),
        ],
        vec![
            ("cookie", cookie.clone()),
            ("origin", UI_ORIGIN.to_owned()),
            ("content-type", "text/plain".to_owned()),
            ("x-csrf-token", csrf.clone()),
        ],
        vec![
            ("cookie", cookie.clone()),
            ("origin", UI_ORIGIN.to_owned()),
            ("content-type", "application/json".to_owned()),
            ("sec-fetch-site", "cross-site".to_owned()),
            ("x-csrf-token", csrf.clone()),
        ],
        vec![
            ("cookie", cookie.clone()),
            ("origin", UI_ORIGIN.to_owned()),
            ("content-type", "application/json".to_owned()),
            ("x-csrf-token", format!("{csrf}A")),
        ],
    ];
    for headers in attacks {
        let borrowed = headers
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect::<Vec<_>>();
        assert_csrf_rejected(&backend, "POST", &borrowed).await;
    }

    assert_csrf_rejected(
        &backend,
        "POST",
        &[
            ("cookie", &cookie),
            ("origin", UI_ORIGIN),
            ("content-type", "application/json"),
            ("x-csrf-token", &csrf),
            ("x-csrf-token", &csrf),
        ],
    )
    .await;
    assert_csrf_rejected(
        &backend,
        "POST",
        &[
            ("cookie", &cookie),
            ("origin", UI_ORIGIN),
            ("origin", UI_ORIGIN),
            ("content-type", "application/json"),
            ("x-csrf-token", &csrf),
        ],
    )
    .await;
    assert_csrf_rejected(
        &backend,
        "PUT",
        &[
            ("cookie", &cookie),
            ("origin", UI_ORIGIN),
            ("content-type", "application/json"),
            ("x-csrf-token", "wrong"),
        ],
    )
    .await;
    assert_eq!(backend.revocations.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn logout_rejects_invalid_json_without_revoking() {
    let backend = Arc::new(BrowserBackend::new());
    let cookie = session_cookie_header(false);
    let csrf = BrowserBackend::csrf_value();
    for body in ["{", r#"{"unexpected":true}"#] {
        let response = app(&backend)
            .oneshot(request(
                "POST",
                "/api/v1/auth/logout",
                &[
                    ("cookie", &cookie),
                    ("origin", UI_ORIGIN),
                    ("content-type", "application/json"),
                    ("x-csrf-token", &csrf),
                ],
                body,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(error_code(response).await, "invalid_request");
    }
    assert_eq!(backend.revocations.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn logout_reports_success_only_after_commit_and_clears_the_exact_cookie() {
    let backend = Arc::new(BrowserBackend::new());
    let cookie = session_cookie_header(true);
    let csrf = BrowserBackend::csrf_value();
    let valid_headers = [
        ("cookie", cookie.as_str()),
        ("origin", UI_ORIGIN),
        ("content-type", "application/json"),
        ("sec-fetch-site", "same-site"),
        ("x-csrf-token", csrf.as_str()),
    ];
    let response = production_app(&backend)
        .oneshot(request("POST", "/api/v1/auth/logout", &valid_headers, "{}"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(backend.revocations.load(Ordering::SeqCst), 1);
    let clearing = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(clearing.starts_with("__Host-linex_session=; Path=/; Max-Age=0;"));
    assert!(clearing.contains("HttpOnly; SameSite=Lax; Secure"));
    assert!(!clearing.contains("Domain="));

    let repeated = production_app(&backend)
        .oneshot(request("POST", "/api/v1/auth/logout", &valid_headers, "{}"))
        .await
        .unwrap();
    assert_eq!(repeated.status(), StatusCode::UNAUTHORIZED);
    assert!(repeated.headers().get(header::SET_COOKIE).is_some());
}

#[tokio::test]
async fn logout_database_failure_is_not_success_and_does_not_clear_the_cookie() {
    let backend = Arc::new(BrowserBackend::new());
    *backend.revocation_failure.lock().unwrap() = Some(SessionFailure::Unavailable);
    let cookie = session_cookie_header(false);
    let csrf = BrowserBackend::csrf_value();
    let response = app(&backend)
        .oneshot(request(
            "POST",
            "/api/v1/auth/logout",
            &[
                ("cookie", &cookie),
                ("origin", UI_ORIGIN),
                ("content-type", "application/json"),
                ("x-csrf-token", &csrf),
            ],
            "{}",
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(response.headers().get(header::SET_COOKIE).is_none());
    assert!(backend.active.load(Ordering::SeqCst));
}

#[tokio::test]
async fn m2_3_routes_share_csrf_and_reestablish_numeric_admin_authority() {
    let backend = Arc::new(BrowserBackend::new());
    let cookie = session_cookie_header(false);
    let organization_id = linex_domain::OrganizationId::generate();
    let without_csrf = app(&backend)
        .oneshot(request(
            "PATCH",
            &format!("/api/v1/organizations/{organization_id}"),
            &[
                ("cookie", &cookie),
                ("origin", UI_ORIGIN),
                ("content-type", "application/json"),
                ("if-match", "\"rev-1\""),
            ],
            r#"{"display_name":"Changed"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(without_csrf.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(without_csrf).await, "csrf_validation_failed");

    let csrf = BrowserBackend::csrf_value();
    let valid_browser_proof = app(&backend)
        .oneshot(request(
            "PATCH",
            &format!("/api/v1/organizations/{organization_id}"),
            &[
                ("cookie", &cookie),
                ("origin", UI_ORIGIN),
                ("content-type", "application/json"),
                ("if-match", "\"rev-1\""),
                ("x-csrf-token", &csrf),
            ],
            r#"{"display_name":"Changed"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(
        valid_browser_proof.status(),
        StatusCode::SERVICE_UNAVAILABLE
    );

    let admin = app(&backend)
        .oneshot(request(
            "GET",
            "/api/v1/admin/organizations",
            &[("cookie", &cookie)],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(admin.status(), StatusCode::FORBIDDEN);
    assert_eq!(error_code(admin).await, "forbidden");
}

#[tokio::test]
async fn m2_5_viewer_projection_is_structurally_safe_and_guesses_do_not_enumerate() {
    let backend = Arc::new(BrowserBackend::new());
    *backend.organization_role.lock().unwrap() = OrganizationRole::Member;
    *backend.project_role.lock().unwrap() = Some(ProjectRole::Viewer);
    let cookie = session_cookie_header(false);
    let route = format!("/api/v1/projects/{}", backend.project_id);

    let response = app(&backend)
        .oneshot(request("GET", &route, &[("cookie", &cookie)], ""))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = to_bytes(response.into_body(), 4096).await.unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        payload
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(
            ["created_at", "id", "display_name", "state", "revision"].map(str::to_owned)
        )
    );
    assert_eq!(payload["id"], backend.project_id.to_string());
    let serialized = payload.to_string().to_ascii_lowercase();
    for forbidden in [
        "source",
        "repository",
        "provider",
        "credential",
        "secret",
        "prompt",
        "log",
        "attachment",
        "artifact",
    ] {
        assert!(!serialized.contains(forbidden));
    }

    for guessed in [
        format!("/api/v1/projects/{}", ProjectId::generate()),
        "/api/v1/projects/not-a-uuid".to_owned(),
        "/api/v1/projects/%FF".to_owned(),
    ] {
        let response = app(&backend)
            .oneshot(request("GET", &guessed, &[("cookie", &cookie)], ""))
            .await
            .unwrap();
        assert_stable_api_error(response, StatusCode::NOT_FOUND, "not_found").await;
    }

    *backend.project_role.lock().unwrap() = None;
    let unassigned = app(&backend)
        .oneshot(request("GET", &route, &[("cookie", &cookie)], ""))
        .await
        .unwrap();
    assert_stable_api_error(unassigned, StatusCode::NOT_FOUND, "not_found").await;
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "one route contract keeps CSRF, conditional, bounds, envelope, and admin assertions together"
)]
async fn m2_4_role_routes_enforce_browser_conditionals_bounds_and_admin_scope() {
    let backend = Arc::new(BrowserBackend::new());
    let cookie = session_cookie_header(false);
    let csrf = BrowserBackend::csrf_value();
    let collection = format!("/api/v1/projects/{}/roles", backend.project_id);
    let body = format!(
        r#"{{"organization_membership_id":"{}","role":"developer"}}"#,
        backend.membership_id
    );

    let initial = app(&backend)
        .oneshot(request("GET", &collection, &[("cookie", &cookie)], ""))
        .await
        .unwrap();
    assert_eq!(initial.status(), StatusCode::OK);

    let missing_csrf = app(&backend)
        .oneshot(request(
            "POST",
            &collection,
            &[
                ("cookie", &cookie),
                ("origin", UI_ORIGIN),
                ("content-type", "application/json"),
                ("idempotency-key", "project-role-key-0001"),
            ],
            &body,
        ))
        .await
        .unwrap();
    assert_stable_api_error(
        missing_csrf,
        StatusCode::FORBIDDEN,
        "csrf_validation_failed",
    )
    .await;

    let missing_key = app(&backend)
        .oneshot(request(
            "POST",
            &collection,
            &[
                ("cookie", &cookie),
                ("origin", UI_ORIGIN),
                ("content-type", "application/json"),
                ("x-csrf-token", &csrf),
            ],
            &body,
        ))
        .await
        .unwrap();
    assert_stable_api_error(
        missing_key,
        StatusCode::BAD_REQUEST,
        "idempotency_key_required",
    )
    .await;

    let created = app(&backend)
        .oneshot(request(
            "POST",
            &collection,
            &[
                ("cookie", &cookie),
                ("origin", UI_ORIGIN),
                ("content-type", "application/json"),
                ("x-csrf-token", &csrf),
                ("idempotency-key", "project-role-key-0001"),
            ],
            &body,
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    assert_eq!(created.headers()[header::ETAG], "\"rev-1\"");
    let assignment_id = backend.assignments.lock().unwrap()[0].id;
    assert_eq!(
        created.headers()[header::LOCATION],
        format!(
            "/api/v1/projects/{}/roles/{assignment_id}",
            backend.project_id
        )
    );

    let item = format!("{collection}/{assignment_id}");
    let missing_precondition = app(&backend)
        .oneshot(request(
            "PATCH",
            &item,
            &[
                ("cookie", &cookie),
                ("origin", UI_ORIGIN),
                ("content-type", "application/json"),
                ("x-csrf-token", &csrf),
            ],
            r#"{"role":"viewer"}"#,
        ))
        .await
        .unwrap();
    assert_stable_api_error(
        missing_precondition,
        StatusCode::PRECONDITION_REQUIRED,
        "precondition_required",
    )
    .await;

    let changed = app(&backend)
        .oneshot(request(
            "PATCH",
            &item,
            &[
                ("cookie", &cookie),
                ("origin", UI_ORIGIN),
                ("content-type", "application/json"),
                ("x-csrf-token", &csrf),
                ("if-match", "\"rev-1\""),
            ],
            r#"{"role":"viewer"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(changed.status(), StatusCode::OK);
    assert_eq!(changed.headers()[header::ETAG], "\"rev-2\"");

    let stale = app(&backend)
        .oneshot(request(
            "PATCH",
            &item,
            &[
                ("cookie", &cookie),
                ("origin", UI_ORIGIN),
                ("content-type", "application/json"),
                ("x-csrf-token", &csrf),
                ("if-match", "\"rev-1\""),
            ],
            r#"{"role":"operator"}"#,
        ))
        .await
        .unwrap();
    assert_stable_api_error(stale, StatusCode::PRECONDITION_FAILED, "revision_conflict").await;

    for uri in [
        "/api/v1/projects/%FF/roles".to_owned(),
        format!("{collection}?limit=0"),
        format!("{collection}?unknown=true"),
    ] {
        let response = app(&backend)
            .oneshot(request("GET", &uri, &[("cookie", &cookie)], ""))
            .await
            .unwrap();
        let (status, code) = if uri.contains("%FF") {
            (StatusCode::NOT_FOUND, "not_found")
        } else {
            (StatusCode::BAD_REQUEST, "invalid_request")
        };
        assert_stable_api_error(response, status, code).await;
    }

    backend.admin_allowed.store(true, Ordering::SeqCst);
    let admin_collection = format!(
        "/api/v1/admin/organizations/{}/projects/{}/roles",
        backend.organization_id, backend.project_id
    );
    let missing_reason = app(&backend)
        .oneshot(request(
            "GET",
            &admin_collection,
            &[("cookie", &cookie)],
            "",
        ))
        .await
        .unwrap();
    assert_stable_api_error(missing_reason, StatusCode::BAD_REQUEST, "invalid_request").await;

    let authority_lookups = backend.project_authority_lookups.load(Ordering::SeqCst);
    for collection in [
        admin_collection.clone(),
        format!(
            "/api/v1/admin/organizations/{}/projects/{}/roles",
            backend.organization_id,
            ProjectId::generate()
        ),
    ] {
        let malformed_cursor = app(&backend)
            .oneshot(request(
                "GET",
                &format!("{collection}?cursor=malformed"),
                &[
                    ("cookie", &cookie),
                    ("x-linex-admin-reason", "Synthetic support verification"),
                ],
                "",
            ))
            .await
            .unwrap();
        assert_stable_api_error(malformed_cursor, StatusCode::BAD_REQUEST, "invalid_request").await;
    }
    assert_eq!(
        backend.project_authority_lookups.load(Ordering::SeqCst),
        authority_lookups,
        "a malformed admin cursor must be rejected before any project lookup"
    );

    let admin_list = app(&backend)
        .oneshot(request(
            "GET",
            &admin_collection,
            &[
                ("cookie", &cookie),
                ("x-linex-admin-reason", "Synthetic support verification"),
            ],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(admin_list.status(), StatusCode::OK);

    let admin_membership_id = MembershipId::generate();
    let admin_body =
        format!(r#"{{"organization_membership_id":"{admin_membership_id}","role":"operator"}}"#);
    let admin_created = app(&backend)
        .oneshot(request(
            "POST",
            &admin_collection,
            &[
                ("cookie", &cookie),
                ("origin", UI_ORIGIN),
                ("content-type", "application/json"),
                ("x-csrf-token", &csrf),
                ("idempotency-key", "admin-project-role-key-0001"),
                ("x-linex-admin-reason", "Synthetic support recovery"),
            ],
            &admin_body,
        ))
        .await
        .unwrap();
    assert_eq!(admin_created.status(), StatusCode::CREATED);
    assert!(
        admin_created.headers()[header::LOCATION]
            .to_str()
            .unwrap()
            .starts_with(&admin_collection)
    );

    let oversized = format!(r#"{{"role":"viewer","padding":"{}"}}"#, "x".repeat(5000));
    let bounded = app(&backend)
        .oneshot(request(
            "PATCH",
            &item,
            &[
                ("cookie", &cookie),
                ("origin", UI_ORIGIN),
                ("content-type", "application/json"),
                ("x-csrf-token", &csrf),
                ("if-match", "\"rev-2\""),
            ],
            &oversized,
        ))
        .await
        .unwrap();
    assert_stable_api_error(bounded, StatusCode::BAD_REQUEST, "invalid_request").await;

    let removed = app(&backend)
        .oneshot(request(
            "DELETE",
            &item,
            &[
                ("cookie", &cookie),
                ("origin", UI_ORIGIN),
                ("content-type", "application/json"),
                ("x-csrf-token", &csrf),
                ("if-match", "\"rev-2\""),
            ],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(removed.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn credentialed_cors_preflight_is_exact_and_runs_before_authentication() {
    let backend = Arc::new(BrowserBackend::new());
    let response = app(&backend)
        .oneshot(request(
            "OPTIONS",
            "/api/v1/auth/logout",
            &[
                ("origin", UI_ORIGIN),
                ("access-control-request-method", "POST"),
                (
                    "access-control-request-headers",
                    "content-type,x-csrf-token",
                ),
            ],
            "",
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
        UI_ORIGIN
    );
    assert_eq!(
        response.headers()[header::ACCESS_CONTROL_ALLOW_CREDENTIALS],
        "true"
    );
    assert!(response.headers().get(header::SET_COOKIE).is_none());

    let hostile = app(&backend)
        .oneshot(request(
            "OPTIONS",
            "/api/v1/auth/logout",
            &[
                ("origin", "https://hostile.invalid"),
                ("access-control-request-method", "POST"),
            ],
            "",
        ))
        .await
        .unwrap();
    assert!(
        hostile
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none(),
        "hostile preflight response headers: {:?}",
        hostile.headers()
    );
}

#[tokio::test]
async fn manager_security_headers_cover_success_error_redirect_and_not_found() {
    let backend = Arc::new(BrowserBackend::new());
    let cookie = session_cookie_header(true);
    for response in [
        production_app(&backend)
            .oneshot(request("GET", "/api/v1/me", &[("cookie", &cookie)], ""))
            .await
            .unwrap(),
        production_app(&backend)
            .oneshot(request("GET", "/api/v1/me", &[], ""))
            .await
            .unwrap(),
        production_app(&backend)
            .oneshot(request("GET", "/api/v1/missing", &[], ""))
            .await
            .unwrap(),
        production_app(&backend)
            .oneshot(request("GET", "/api/v1/auth/github/callback", &[], ""))
            .await
            .unwrap(),
    ] {
        assert_eq!(
            response.headers()[header::CONTENT_SECURITY_POLICY],
            "default-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'"
        );
        assert_eq!(response.headers()[header::X_FRAME_OPTIONS], "DENY");
        assert_eq!(
            response.headers()[header::X_CONTENT_TYPE_OPTIONS],
            "nosniff"
        );
        assert_eq!(response.headers()[header::REFERRER_POLICY], "no-referrer");
        assert_eq!(response.headers()["x-xss-protection"], "0");
        assert_eq!(
            response.headers()["cross-origin-opener-policy"],
            "same-origin"
        );
        assert_eq!(
            response.headers()["cross-origin-resource-policy"],
            "same-site"
        );
        assert_eq!(
            response.headers()[header::STRICT_TRANSPORT_SECURITY],
            "max-age=31536000"
        );
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert!(response.headers().get("permissions-policy").is_some());
    }

    let development = app(&backend)
        .oneshot(request("GET", "/api/v1/me", &[("cookie", &cookie)], ""))
        .await
        .unwrap();
    assert!(
        development
            .headers()
            .get(header::STRICT_TRANSPORT_SECURITY)
            .is_none()
    );
}
