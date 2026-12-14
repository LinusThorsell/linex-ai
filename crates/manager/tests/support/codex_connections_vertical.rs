use super::*;
use linex_application::{
    TenancyFailure, UserSelfTenancyRepository, authorize_organization_member,
    authorize_organization_owner,
    codex_credentials::{
        ApiKey, ChatGptAccount, CodexCredentialRepository, DeviceCode, DeviceLease,
        service::CodexCredentialService,
    },
    connections::{ConnectionAuthority, ConnectionHealth},
    ports::providers::{
        CodexAuthProvider, CodexDeviceProcess, CompletedDeviceLogin, StartedDeviceLogin,
    },
};
use linex_domain::ConnectionOperationId;
use linex_manager::{codex_auth::DEVICE_URL, http::codex_credentials::CodexApi};
use sqlx::{Connection, PgConnection};
use std::{sync::Mutex, time::Duration};
use tokio::sync::{Barrier, Semaphore, watch};

pub(super) const KEY: &str = "synthetic-codex-vertical-api-canary-XE78";
pub(super) const BUNDLE: &[u8] = b"synthetic-codex-vertical-bundle-canary";
pub(super) const DEVICE: &[u8] = b"DEMO-5879";

struct FakeCodex {
    starts: AtomicUsize,
    finish: Arc<Semaphore>,
    drops: Arc<AtomicUsize>,
    check_barrier: Mutex<Option<Arc<Barrier>>>,
}

impl Default for FakeCodex {
    fn default() -> Self {
        Self {
            starts: AtomicUsize::new(0),
            finish: Arc::new(Semaphore::new(0)),
            drops: Arc::new(AtomicUsize::new(0)),
            check_barrier: Mutex::new(None),
        }
    }
}

struct Device(Arc<Semaphore>, Arc<AtomicUsize>);
impl CodexDeviceProcess for Device {
    fn finish(&mut self) -> BoxFuture<'_, Result<CompletedDeviceLogin, ConnectionHealth>> {
        Box::pin(async move {
            self.0.acquire().await.unwrap().forget();
            Ok(CompletedDeviceLogin {
                account: ChatGptAccount {
                    masked_identity: "c***".into(),
                    plan: "plus",
                },
                bundle: ProtocolSecret::new(BUNDLE.to_vec()),
            })
        })
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.1.fetch_add(1, Ordering::SeqCst);
    }
}

impl CodexAuthProvider for FakeCodex {
    fn check_api_key<'a>(&'a self, key: &'a ApiKey) -> BoxFuture<'a, ConnectionHealth> {
        Box::pin(async move {
            let barrier = self.check_barrier.lock().unwrap().take();
            if let Some(barrier) = barrier {
                barrier.wait().await;
            }
            if key.secret().expose() == KEY.as_bytes() {
                ConnectionHealth::Healthy
            } else {
                ConnectionHealth::Denied
            }
        })
    }

    fn check_chatgpt<'a>(
        &'a self,
        bundle: &'a ProtocolSecret,
    ) -> BoxFuture<'a, linex_application::codex_credentials::CredentialCheck> {
        Box::pin(async move {
            if bundle.expose() == BUNDLE {
                ConnectionHealth::Healthy.into()
            } else {
                ConnectionHealth::Denied.into()
            }
        })
    }

    fn begin_device_login(
        &self,
        _: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<StartedDeviceLogin, ConnectionHealth>> {
        Box::pin(async move {
            self.starts.fetch_add(1, Ordering::SeqCst);
            Ok(StartedDeviceLogin {
                code: DeviceCode::new(ProtocolSecret::new(DEVICE.to_vec())).unwrap(),
                process: Box::new(Device(self.finish.clone(), self.drops.clone())),
            })
        })
    }
}

fn service(
    repository: Arc<PostgresPersistence>,
    provider: Arc<FakeCodex>,
) -> CodexCredentialService {
    let loaded = ManagerConfig::load(&Configuration, &Configuration).unwrap();
    CodexCredentialService {
        repository,
        provider,
        encryption: Arc::new(
            Keyring::from_config(loaded.config.encryption.as_ref().unwrap()).unwrap(),
        ),
    }
}

fn replica(
    repository: Arc<PostgresPersistence>,
    provider: Arc<FakeCodex>,
) -> (Router, watch::Sender<bool>) {
    let loaded = ManagerConfig::load(&Configuration, &Configuration).unwrap();
    let mut auth = AuthState::new(
        repository.clone(),
        Arc::new(
            GitHubOAuthAdapter::new(
                "unused-client".into(),
                "unused-synthetic-secret".into(),
                "2026-03-10".into(),
                GitHubOAuthEndpoints::github_com(),
            )
            .unwrap(),
        ),
        "http://localhost/api/v1/auth/github/callback".into(),
        "http://localhost:3000/auth/complete".into(),
        "http://localhost:3000".into(),
        &loaded.config.session,
        &[44_001],
    )
    .unwrap();
    let (stop, stopped) = watch::channel(false);
    auth.codex_credentials = Some(CodexApi::new(service(repository, provider), stopped, true));
    let trusted = ProxyPolicy::new(vec!["127.0.0.1/32".parse().unwrap()]);
    (
        linex_manager::http::router_with_auth(
            Arc::new(UnavailableDatabaseProbe),
            trusted,
            Some(auth),
        ),
        stop,
    )
}

async fn owner(f: &Fixture) -> ConnectionAuthority {
    let user = AuthenticatedUserContext::from_authenticated_session(
        f.owner_user,
        CorrelationId::generate(),
    );
    let membership = f.p.membership_authorization(user, f.org).await.unwrap();
    ConnectionAuthority::Owner(
        authorize_organization_owner(
            authorize_organization_member(user, f.org, membership).unwrap(),
        )
        .unwrap(),
    )
}

async fn wait_for(app: &Router, path: &str, cookie: &str, state: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let response = send(app, "GET", path, cookie, None, &[]).await;
            assert_eq!(response.status, StatusCode::OK, "{:?}", response.body);
            if response.body["state"] == state {
                return response.body;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap()
}

async fn connect(app: &Router, path: &str, cookie: &str, tag: &str, key: &str) -> Reply {
    send(
        app,
        "PATCH",
        path,
        cookie,
        Some(json!({ "api_key": key })),
        &[
            ("If-Match", tag),
            ("Forwarded", "for=192.0.2.77;proto=https"),
        ],
    )
    .await
}

async fn start(app: &Router, root: &str, cookie: &str, tag: &str) -> String {
    let key = ConnectionOperationId::generate().to_string();
    let reply = request_device(app, root, cookie, tag, &key).await;
    assert_eq!(reply.status, StatusCode::ACCEPTED, "{:?}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

async fn request_device(app: &Router, root: &str, cookie: &str, tag: &str, key: &str) -> Reply {
    send(
        app,
        "POST",
        &format!("{root}/device-attempts"),
        cookie,
        Some(json!({})),
        &[("If-Match", tag), ("Idempotency-Key", key)],
    )
    .await
}

async fn force_lease_expiry(id: ConnectionOperationId) {
    let url = std::env::var("LINEX_TEST_DATABASE_MIGRATION_URL").unwrap();
    let mut connection = PgConnection::connect(&url).await.unwrap();
    let mut tx = connection.begin().await.unwrap();
    sqlx::query("ALTER TABLE linex.codex_device_attempts NO FORCE ROW LEVEL SECURITY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let updated = sqlx::query(
        "UPDATE linex.codex_device_attempts SET created_at = clock_timestamp() - interval '30 seconds',
          lease_until = clock_timestamp() - interval '1 second' WHERE id = $1",
    ).bind(id.as_uuid()).execute(&mut *tx).await.unwrap();
    assert_eq!(updated.rows_affected(), 1);
    sqlx::query("ALTER TABLE linex.codex_device_attempts FORCE ROW LEVEL SECURITY")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

pub(super) async fn connections_and_leases(f: &Fixture, project: &str) {
    let provider = Arc::new(FakeCodex::default());
    let (app, stop) = replica(f.p.clone(), provider.clone());
    let replica_url = std::env::var("LINEX_TEST_DATABASE_RUNTIME_URL").unwrap();
    let peer_repository = Arc::new(
        PostgresPersistence::connect_lazy(
            RuntimeDatabaseOptions::parse(&replica_url, ConnectionSecurity::Production).unwrap(),
            RuntimePoolConfig::new(3).unwrap(),
        )
        .unwrap(),
    );
    let peer_provider = Arc::new(FakeCodex::default());
    let (peer, _peer_stop) = replica(peer_repository.clone(), peer_provider.clone());
    let root = format!("/api/v1/organizations/{}/credentials/codex", f.org);
    authorize_and_connect(f, &app, &root).await;

    let first = assert_reconnect(f, &app, &peer, &root).await;
    let operation = format!("{root}/device-attempts/{first}");
    assert_eq!(peer_provider.starts.load(Ordering::SeqCst), 0);

    let lease = DeviceLease {
        attempt: first.parse().unwrap(),
        owner: ConnectionOperationId::generate(),
    };
    assert_eq!(
        peer_repository
            .renew_device_attempt(owner(f).await, lease)
            .await
            .unwrap_err(),
        TenancyFailure::InvalidTransition
    );

    let barrier = Arc::new(Barrier::new(2));
    *provider.check_barrier.lock().unwrap() = Some(barrier.clone());
    *peer_provider.check_barrier.lock().unwrap() = Some(barrier);
    let (left, right) = tokio::time::timeout(Duration::from_secs(8), async {
        tokio::join!(
            connect(&app, &root, &f.owner, "\"rev-2\"", KEY),
            connect(&peer, &root, &f.owner, "\"rev-2\"", KEY),
        )
    })
    .await
    .unwrap();
    let statuses = [left.status, right.status];
    assert!(
        statuses.contains(&StatusCode::OK) && statuses.contains(&StatusCode::PRECONDITION_FAILED)
    );
    provider.finish.add_permits(1);
    let stale = wait_for(&peer, &operation, &f.owner, "failed").await;
    assert_eq!(stale["error_code"], "revision_conflict");
    assert!(stale["user_code"].is_null());
    assert_eq!(
        send(&peer, "GET", &root, &f.owner, None, &[]).await.body["revision"],
        3
    );

    let second = start(&app, &root, &f.owner, "\"rev-3\"").await;
    let operation = format!("{root}/device-attempts/{second}");
    wait_for(&peer, &operation, &f.owner, "awaiting_user").await;
    force_lease_expiry(second.parse().unwrap()).await;
    provider.finish.add_permits(1);
    let restart = wait_for(&peer, &operation, &f.owner, "restart_required").await;
    assert!(restart["user_code"].is_null());
    assert!(restart["verification_url"].is_null());

    let third = start(&app, &root, &f.owner, "\"rev-3\"").await;
    let operation = format!("{root}/device-attempts/{third}");
    wait_for(&peer, &operation, &f.owner, "awaiting_user").await;
    provider.finish.add_permits(1);
    assert!(wait_for(&peer, &operation, &f.owner, "connected").await["user_code"].is_null());
    let checked = send(
        &peer,
        "POST",
        &format!("{root}/test"),
        &f.owner,
        Some(json!({})),
        &[("If-Match", "\"rev-4\"")],
    )
    .await;
    assert_eq!(checked.status, StatusCode::OK);
    let current = &checked.body["credential"];
    assert_eq!(current["plan"], "plus");
    assert_eq!(current["masked_identity"], "c***");
    assert_eq!(current["kind"], "chatgpt");
    assert!(
        !checked
            .body
            .to_string()
            .contains(std::str::from_utf8(BUNDLE).unwrap())
    );
    assert_eq!(provider.drops.load(Ordering::SeqCst), 3);
    operator_projection(f, project, &peer, &root).await;
    let fourth = start(&app, &root, &f.owner, "\"rev-5\"").await;
    let operation = format!("{root}/device-attempts/{fourth}");
    wait_for(&peer, &operation, &f.owner, "awaiting_user").await;
    stop.send(true).unwrap();
    assert!(wait_for(&peer, &operation, &f.owner, "restart_required").await["user_code"].is_null());
    revoked_authority_cannot_activate(f).await;
    peer_repository.close().await;
}

async fn assert_reconnect(f: &Fixture, app: &Router, peer: &Router, root: &str) -> String {
    let initial = request_device(
        app,
        root,
        &f.owner,
        "\"rev-2\"",
        "codex-vertical-device-replay",
    )
    .await;
    assert_eq!(initial.status, StatusCode::ACCEPTED);
    let first = initial.body["id"].as_str().unwrap();
    let operation = format!("{root}/device-attempts/{first}");
    let status = wait_for(peer, &operation, &f.owner, "awaiting_user").await;
    assert_eq!(status["verification_url"], DEVICE_URL);
    assert_eq!(status["user_code"], std::str::from_utf8(DEVICE).unwrap());
    let reconnected = send(
        peer,
        "GET",
        &format!("{root}/device-attempts"),
        &f.owner,
        None,
        &[],
    )
    .await;
    assert_eq!(reconnected.body["id"], first);
    let duplicate = request_device(
        peer,
        root,
        &f.owner,
        "\"rev-2\"",
        "codex-vertical-device-replay",
    )
    .await;
    assert_eq!(duplicate.status, StatusCode::ACCEPTED);
    assert_eq!(duplicate.body["id"], first);
    let incompatible = request_device(
        peer,
        root,
        &f.owner,
        "\"rev-3\"",
        "codex-vertical-device-replay",
    )
    .await;
    assert_eq!(incompatible.body["error"]["code"], "idempotency_key_reused");
    let admin = format!(
        "/api/v1/admin/organizations/{}/credentials/codex/device-attempts/{first}",
        f.org
    );
    assert_eq!(
        send(
            peer,
            "GET",
            &admin,
            &f.admin,
            None,
            &[("X-Linex-Admin-Reason", "Inspect test attempt")]
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    first.to_owned()
}

async fn operator_projection(f: &Fixture, project: &str, peer: &Router, root: &str) {
    let members = format!("/api/v1/organizations/{}/members", f.org);
    let member = send(
        &f.app,
        "POST",
        &members,
        &f.owner,
        Some(json!({
            "email": "git-api-other@example.invalid", "role": "member",
        })),
        &[("Idempotency-Key", "codex-vertical-member-admission")],
    )
    .await;
    assert_eq!(member.status, StatusCode::CREATED);
    let id = project.rsplit('/').next().unwrap();
    let roles = format!("/api/v1/projects/{id}/roles");
    let assignment = send(
        &f.app,
        "POST",
        &roles,
        &f.owner,
        Some(json!({
            "organization_membership_id": member.body["id"], "role": "operator",
        })),
        &[("Idempotency-Key", "codex-vertical-operator-assignment")],
    )
    .await;
    assert_eq!(
        assignment.status,
        StatusCode::CREATED,
        "{:?}",
        assignment.body
    );
    let health = format!("{project}/codex-health");
    let metadata = send(peer, "GET", &health, &f.other, None, &[]).await;
    assert_eq!(metadata.status, StatusCode::OK, "{:?}", metadata.body);
    assert_eq!(metadata.body["masked_identity"], "c***");
    assert_eq!(metadata.body["kind"], "chatgpt");
    assert!(metadata.body.get("device_login_available").is_none());
    assert_project_credential_blocker(peer, project, &f.other, false).await;
    assert_eq!(
        send(peer, "GET", root, &f.other, None, &[]).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            peer,
            "GET",
            &format!("{root}/device-attempts"),
            &f.other,
            None,
            &[]
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );

    let runtime_url = std::env::var("LINEX_TEST_DATABASE_RUNTIME_URL").unwrap();
    let mut connection = PgConnection::connect(&runtime_url).await.unwrap();
    let mut tx = connection.begin().await.unwrap();
    sqlx::query("SELECT pg_catalog.set_config('linex.context_mode','tenant',true),
        pg_catalog.set_config('linex.user_id',$1,true), pg_catalog.set_config('linex.organization_id',$2,true),
        pg_catalog.set_config('linex.correlation_id',$3,true),
        pg_catalog.set_config('linex.system_actor','',true), pg_catalog.set_config('linex.platform_admin_id','',true),
        pg_catalog.set_config('linex.bootstrap_operation','',true), pg_catalog.set_config('linex.eligible_email','',true)")
        .bind(f.other_user.to_string()).bind(f.org.to_string()).bind(CorrelationId::generate().to_string())
        .execute(&mut *tx).await.unwrap();
    let rows: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM linex.codex_credential_heads),
                (SELECT count(*) FROM linex.codex_credential_versions),
                (SELECT count(*) FROM linex.codex_device_attempts)",
    )
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    assert_eq!(rows, (1, 0, 0));
    tx.rollback().await.unwrap();

    let role = format!("{roles}/{}", assignment.body["id"].as_str().unwrap());
    let rev = assignment.headers["etag"].to_str().unwrap();
    let changed = send(
        &f.app,
        "PATCH",
        &role,
        &f.owner,
        Some(json!({"role": "developer"})),
        &[("If-Match", rev)],
    )
    .await;
    assert_eq!(changed.status, StatusCode::OK);
    let denied = send(peer, "GET", &health, &f.other, None, &[]).await;
    assert!(matches!(
        denied.status,
        StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
    ));
}

async fn authorize_and_connect(f: &Fixture, app: &Router, root: &str) {
    assert_eq!(
        send(app, "GET", root, &f.other, None, &[]).await.status,
        StatusCode::NOT_FOUND
    );
    let cross = format!(
        "/api/v1/organizations/{}/credentials/codex",
        OrganizationId::generate()
    );
    assert_eq!(
        send(app, "GET", &cross, &f.owner, None, &[]).await.status,
        StatusCode::NOT_FOUND
    );
    let missing_tls = send(
        app,
        "PATCH",
        root,
        &f.owner,
        Some(json!({"api_key": KEY})),
        &[("If-Match", "\"rev-1\"")],
    )
    .await;
    assert_eq!(missing_tls.status, StatusCode::FORBIDDEN);
    let connected = connect(app, root, &f.owner, "\"rev-1\"", KEY).await;
    assert_eq!(connected.status, StatusCode::OK, "{:?}", connected.body);
    assert_eq!(connected.headers["etag"], "\"rev-2\"");
    assert_eq!(connected.body["credential"]["last_four"], "XE78");
    assert!(!connected.body.to_string().contains(KEY));
    let rejected = connect(
        app,
        root,
        &f.owner,
        "\"rev-2\"",
        "synthetic-rejected-codex-key",
    )
    .await;
    assert_eq!(rejected.body["error"]["code"], "credential_unhealthy");
    let admin = root.replacen("/api/v1/", "/api/v1/admin/", 1);
    let read = send(
        app,
        "GET",
        &admin,
        &f.admin,
        None,
        &[("X-Linex-Admin-Reason", "Inspect connection health")],
    )
    .await;
    assert_eq!(read.status, StatusCode::OK);
    assert_eq!(read.body, connected.body);
}

pub(super) async fn seed_live_challenge(f: &Fixture) -> DeviceLease {
    let service = service(f.p.clone(), Arc::new(FakeCodex::default()));
    let authority = owner(f).await;
    let current = service
        .repository
        .credential_status(authority.clone())
        .await
        .unwrap();
    let lease = DeviceLease {
        attempt: ConnectionOperationId::generate(),
        owner: ConnectionOperationId::generate(),
    };
    let mut key_hash = [0; 32];
    key_hash[..16].copy_from_slice(lease.attempt.as_uuid().as_bytes());
    service
        .repository
        .start_device_attempt(
            authority.clone(),
            current.revision,
            lease,
            IdempotencyInput {
                key_hash,
                request_fingerprint: [0; 32],
            },
        )
        .await
        .unwrap();
    let code = DeviceCode::new(ProtocolSecret::new(DEVICE.to_vec())).unwrap();
    let envelope = service.seal_challenge(f.org, lease.attempt, &code).unwrap();
    service
        .repository
        .publish_device_challenge(authority, lease, envelope)
        .await
        .unwrap();
    lease
}

async fn revoked_authority_cannot_activate(f: &Fixture) {
    let lease = seed_live_challenge(f).await;
    let authority = owner(f).await;
    let root = format!("/api/v1/admin/organizations/{}", f.org);
    let reason = (
        "X-Linex-Admin-Reason",
        "Exercise credential authority revocation",
    );
    let original = send(&f.app, "GET", &root, &f.admin, None, &[reason]).await;
    assert_eq!(original.status, StatusCode::OK);
    let suspended = send(
        &f.app,
        "POST",
        &format!("{root}/suspend"),
        &f.admin,
        Some(json!({})),
        &[
            reason,
            ("If-Match", original.headers["etag"].to_str().unwrap()),
        ],
    )
    .await;
    assert_eq!(suspended.status, StatusCode::OK, "{:?}", suspended.body);
    let candidate = service(f.p.clone(), Arc::new(FakeCodex::default()))
        .seal_device_login(
            f.org,
            CompletedDeviceLogin {
                account: ChatGptAccount {
                    masked_identity: "c***".into(),
                    plan: "plus",
                },
                bundle: ProtocolSecret::new(BUNDLE.to_vec()),
            },
        )
        .unwrap();
    assert_eq!(
        f.p.finish_device_attempt(authority.clone(), lease, Ok(candidate))
            .await
            .unwrap_err(),
        TenancyFailure::NotFound
    );
    let unrelated = DeviceLease {
        owner: ConnectionOperationId::generate(),
        ..lease
    };
    f.p.reject_revoked_device_attempt(authority.clone(), unrelated)
        .await
        .unwrap();
    f.p.reject_revoked_device_attempt(authority.clone(), lease)
        .await
        .unwrap();
    let active = send(
        &f.app,
        "POST",
        &format!("{root}/reactivate"),
        &f.admin,
        Some(json!({})),
        &[
            reason,
            ("If-Match", suspended.headers["etag"].to_str().unwrap()),
        ],
    )
    .await;
    assert_eq!(active.status, StatusCode::OK, "{:?}", active.body);
    let record =
        f.p.device_attempt(authority, Some(lease.attempt))
            .await
            .unwrap()
            .unwrap();
    assert_eq!(record.error_code.as_deref(), Some("forbidden"));
    assert!(record.challenge.is_none());
}

pub(super) async fn retired_writer_cannot_activate(f: &Fixture, project: &str) {
    let service = service(f.p.clone(), Arc::new(FakeCodex::default()));
    let authority = owner(f).await;
    let current = service
        .repository
        .credential_status(authority.clone())
        .await
        .unwrap();
    let active = current.current.unwrap();
    let material = service
        .seal_device_login(
            f.org,
            CompletedDeviceLogin {
                account: ChatGptAccount {
                    masked_identity: "x***".into(),
                    plan: "plus",
                },
                bundle: ProtocolSecret::new(BUNDLE.to_vec()),
            },
        )
        .unwrap();
    assert!(matches!(
        service
            .repository
            .activate_credential(authority.clone(), current.revision, material)
            .await,
        Err(TenancyFailure::Unavailable)
    ));
    let unchanged = service
        .repository
        .credential_status(authority)
        .await
        .unwrap();
    assert_eq!(unchanged.revision, current.revision);
    assert_eq!(unchanged.current.unwrap().version, active.version);
    let (app, _stop) = replica(f.p.clone(), Arc::new(FakeCodex::default()));
    let root = format!("/api/v1/organizations/{}/credentials/codex", f.org);
    let tag = format!("\"rev-{}\"", unchanged.revision);
    let removed = send(&app, "DELETE", &root, &f.owner, None, &[("If-Match", &tag)]).await;
    assert_eq!(removed.status, StatusCode::OK);
    assert!(removed.body["credential"].is_null());
    assert_project_credential_blocker(&app, project, &f.owner, true).await;
}

async fn assert_project_credential_blocker(
    app: &Router,
    project: &str,
    actor: &str,
    pending: bool,
) {
    let configuration = send(app, "GET", project, actor, None, &[]).await;
    assert_eq!(configuration.status, StatusCode::OK);
    assert_eq!(
        configuration.body["readiness_blockers"]
            .as_array()
            .unwrap()
            .contains(&json!("codex_credential_pending")),
        pending
    );
}
