//! Normal-CI database contracts. Behavioral provider controls exist only here.
use super::*;
use linex_application::{
    AuthFailure, BoxFuture, ProtocolSecret, SecureRandom,
    connections::{CredentialBinding, CredentialEncryption, EncryptionFailure},
    git_connections::{
        APP_PERMISSIONS,
        lifecycle::{
            GitInvalidation, GitLifecycleRepository, GitLifecycleRoute, GitLifecycleScope,
            GitLifecycleService, VerifiedGitLifecycle,
        },
        service::{GitConnectionService, GitInstallationFactory},
        state::{
            CreateGitAuthorization, GitAuthorizationMode, GitConnectionRepository,
            GitProtocolHashes, GitProtocolMaterial,
        },
    },
    ports::providers::{
        EffectCertainty, ExternalId, FailureKind, GitInstallationAccess, GitInstallationProvider,
        GitInstallationWebhook, InstallationAuthorization, InstallationChange, InstallationEvent,
        InstallationRequestTarget, InstallationSnapshot, InstalledRepository, Observation,
        Operation, ProviderFailure, ProviderKind, ProviderMetadata, ProviderResult,
        RateObservation, RefName, RepositoryInspection, RepositorySelection, Resource,
        ResourceScope, UntrustedText,
    },
};
use linex_domain::{ConnectionOperationId, CredentialVersionId, ProviderConnectionId};

#[path = "discovery_tests.rs"]
mod discovery;

struct FixtureRandom;
impl SecureRandom for FixtureRandom {
    fn bytes(&self, n: usize) -> Result<ProtocolSecret, AuthFailure> {
        Ok(ProtocolSecret::new(vec![0; n]))
    }
}
/// Encryption itself has separate cryptographic tests. This boundary fixture
/// always persists opaque synthetic bytes and never a real provider credential.
struct FixtureEncryption;
impl CredentialEncryption for FixtureEncryption {
    fn encrypt(
        &self,
        _: CredentialBinding,
        _: &ProtocolSecret,
    ) -> Result<linex_application::connections::EncryptedCredential, EncryptionFailure> {
        Err(EncryptionFailure)
    }
    fn decrypt(
        &self,
        _: CredentialBinding,
        _: &linex_application::connections::EncryptedCredential,
    ) -> Result<ProtocolSecret, EncryptionFailure> {
        Ok(GitProtocolMaterial::new(
            ProtocolSecret::new(vec![b'A'; 43]),
            ProtocolSecret::new(vec![b'E'; 43]),
            ProtocolSecret::new(vec![b'I'; 43]),
        )
        .unwrap()
        .encode())
    }
    fn key_versions(&self) -> Vec<String> {
        vec!["github-fixture-v1".to_owned()]
    }
}
struct FixtureFactory {
    pause: Option<Pause>,
    repository_count: Option<usize>,
}
impl GitInstallationFactory for FixtureFactory {
    fn create(
        &self,
        access: Arc<dyn GitInstallationAccess>,
    ) -> Result<Arc<dyn GitInstallationProvider>, ProviderFailure> {
        Ok(Arc::new(FixtureProvider {
            access,
            repository_count: self.repository_count,
            pause: self.pause.clone(),
        }))
    }
}
struct FixtureProvider {
    pause: Option<Pause>,
    repository_count: Option<usize>,
    access: Arc<dyn GitInstallationAccess>,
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
fn fixture_failure() -> ProviderFailure {
    ProviderFailure {
        kind: FailureKind::InvalidData,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(metadata(Operation::GitInstallationRead)),
    }
}
fn installed(scope: &ResourceScope, id: &str) -> InstalledRepository {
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
impl GitInstallationProvider for FixtureProvider {
    fn installation_authorization_url(
        &self,
        _: &ProtocolSecret,
        _: &str,
        _: &str,
    ) -> Result<String, ProviderFailure> {
        Ok("https://github.com/login/oauth/authorize".to_owned())
    }
    fn verify_installation<'a>(
        &'a self,
        context: linex_application::TenantContext,
        scope: &'a ResourceScope,
        authorization: InstallationAuthorization,
    ) -> BoxFuture<'a, ProviderResult<InstallationSnapshot>> {
        Box::pin(async move {
            if authorization.expected_actor.get() != 40_002 {
                return Err(fixture_failure());
            }
            let target = InstallationRequestTarget::VerifyInstallation;
            let reservation = self.access.authorize(context, scope, &target).await?;
            self.access.recheck(context, scope, &target).await?;
            self.access
                .observe(reservation, RateObservation::default(), false)
                .await?;
            Ok(Observation {
                value: InstallationSnapshot {
                    scope: scope.clone(),
                    account_id: ExternalId::new("88").unwrap(),
                    account_name: UntrustedText::new("example").unwrap(),
                    permissions: APP_PERMISSIONS.to_vec(),
                    repositories: self.repository_count.map_or_else(
                        || {
                            vec![
                                RepositorySelection {
                                    repository: installed(scope, "456"),
                                    actor_can_administer: true,
                                },
                                RepositorySelection {
                                    repository: installed(scope, "457"),
                                    actor_can_administer: true,
                                },
                                RepositorySelection {
                                    repository: installed(scope, "458"),
                                    actor_can_administer: false,
                                },
                            ]
                        },
                        |count| {
                            (1..=count)
                                .map(|id| RepositorySelection {
                                    repository: installed(scope, &id.to_string()),
                                    actor_can_administer: true,
                                })
                                .collect()
                        },
                    ),
                },
                metadata: metadata(Operation::GitInstallationAuthorization),
            })
        })
    }
    fn inspect_repository<'a>(
        &'a self,
        context: linex_application::TenantContext,
        repository: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<RepositoryInspection>> {
        Box::pin(async move {
            let target = InstallationRequestTarget::InspectRepository(repository.id.clone());
            self.access
                .authorize(context, &repository.scope, &target)
                .await?;
            if let Some(pause) = &self.pause {
                pause.entered.notify_one();
                pause.release.notified().await;
            }
            self.access
                .recheck(context, &repository.scope, &target)
                .await?;
            Ok(Observation {
                value: RepositoryInspection {
                    initialized: Some(true),
                    repository: installed(&repository.scope, repository.id.as_str()),
                    permissions: APP_PERMISSIONS.to_vec(),
                },
                metadata: metadata(Operation::GitInstallationRead),
            })
        })
    }
}
struct FixtureWebhook {
    change: InstallationChange,
}
impl GitInstallationWebhook for FixtureWebhook {
    fn verify_installation_event(
        &self,
        delivery: &str,
        _: &str,
        signature: &str,
        _: &[u8],
    ) -> Result<InstallationEvent, ProviderFailure> {
        if signature != "synthetic-verified-proof" {
            return Err(fixture_failure());
        }
        Ok(InstallationEvent {
            app_id: ExternalId::new("7").unwrap(),
            delivery_id: ExternalId::new(delivery).unwrap(),
            installation_id: ExternalId::new("123").unwrap(),
            account_id: ExternalId::new("88").unwrap(),
            change: self.change.clone(),
        })
    }
}
#[derive(Clone)]
struct Pause {
    entered: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}
struct GitFixture {
    administrator: linex_application::PlatformAdminContext,
    first: Arc<PostgresPersistence>,
    second: Arc<PostgresPersistence>,
    authority: linex_application::connections::ConnectionAuthority,
    other: linex_application::connections::ConnectionAuthority,
    service: Arc<GitConnectionService>,
    migration_url: String,
}
impl GitFixture {
    async fn new() -> Self {
        Self::through(None).await
    }

    async fn through(version: Option<i64>) -> Self {
        let runtime_url = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
        let migration_url = required_test_url("LINEX_TEST_DATABASE_MIGRATION_URL");
        reset_schema(&migration_url).await;
        if let Some(version) = version {
            let mut connection = migration_connection(&migration_url).await;
            embedded_migrator()
                .run_to(version, &mut connection)
                .await
                .unwrap();
        } else {
            migrate(&runtime_url, &migration_url).await;
        }
        Self::from_schema(&runtime_url, migration_url).await
    }

    async fn from_schema(runtime_url: &str, migration_url: String) -> Self {
        use linex_application::connections::{ConnectionAuthority, limiter::RatePolicy};
        let first = Arc::new(
            PostgresPersistence::connect_lazy(
                runtime_options(runtime_url),
                RuntimePoolConfig::new(4).unwrap(),
            )
            .unwrap(),
        );
        let second = Arc::new(
            PostgresPersistence::connect_lazy(
                runtime_options(runtime_url),
                RuntimePoolConfig::new(4).unwrap(),
            )
            .unwrap(),
        );
        let mut identities = Vec::new();
        for (id, login, email) in [
            (40_001, "github-admin", "github-admin@example.invalid"),
            (40_002, "github-owner", "github-owner@example.invalid"),
            (40_003, "github-other", "github-other@example.invalid"),
        ] {
            identities.push(
                first
                    .resolve_and_refresh(provider_identity(id, login, Some((email, true))))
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
            &BTreeSet::from([40_001]),
            PlatformScope::Global,
        )
        .unwrap();
        let mut authorities = Vec::new();
        for (i, email, key) in [
            (1, "github-owner@example.invalid", 101),
            (2, "github-other@example.invalid", 102),
        ] {
            let org = OrganizationId::generate();
            first
                .create_organization(
                    admin,
                    CreateOrganizationCommand {
                        organization_id: org,
                        display_name: OrganizationName::new("Duplicate organization").unwrap(),
                        first_membership_id: MembershipId::generate(),
                        first_owner_email: NormalizedEmail::new(email).unwrap(),
                        idempotency: test_idempotency(key),
                    },
                )
                .await
                .unwrap();
            let user = AuthenticatedUserContext::from_authenticated_session(
                identities[i].user_id,
                CorrelationId::generate(),
            );
            let owner = authorize_organization_owner(
                authorize_organization_member(
                    user,
                    org,
                    first.membership_authorization(user, org).await.unwrap(),
                )
                .unwrap(),
            )
            .unwrap();
            authorities.push(ConnectionAuthority::Owner(owner));
        }
        let service = Arc::new(GitConnectionService {
            app_id: 7,
            repository: first.clone(),
            factory: Arc::new(FixtureFactory {
                repository_count: None,
                pause: None,
            }),
            encryption: Arc::new(FixtureEncryption),
            policy: RatePolicy::new(5000, 3, 3600).unwrap(),
            random: Arc::new(FixtureRandom),
            callback_url: "https://manager.example.invalid/api/v1/connections/github/callback"
                .to_owned(),
        });
        Self {
            administrator: admin,
            first,
            second,
            authority: authorities.remove(0),
            other: authorities.remove(0),
            service,
            migration_url,
        }
    }
    fn command(mode: GitAuthorizationMode, key: u8) -> CreateGitAuthorization {
        CreateGitAuthorization {
            id: ConnectionOperationId::generate(),
            mode,
            verifier_version: CredentialVersionId::generate(),
            envelope: linex_application::connections::EncryptedCredential {
                algorithm: "AES-256-GCM".to_owned(),
                key_version: "github-fixture-v1".to_owned(),
                nonce: vec![key; 12],
                ciphertext: vec![0xA7; 146],
            },
            hashes: GitProtocolHashes {
                state: [1; 32],
                browser_binding: [2; 32],
            },
            idempotency: test_idempotency(key),
            app_id: 7,
        }
    }
    async fn connect(
        &self,
        key: u8,
    ) -> linex_application::git_connections::state::GitConnectionRecord {
        let id = ProviderConnectionId::generate();
        let command = Self::command(
            GitAuthorizationMode::Connect {
                id,
                installation_id: 123,
                display_name: "Duplicate connection".to_owned(),
            },
            key,
        );
        let op = command.id;
        self.first
            .start_authorization(self.authority.clone(), command)
            .await
            .unwrap();
        self.service
            .clone()
            .complete_authorization(
                self.authority.clone(),
                id,
                op,
                GitProtocolHashes {
                    state: [1; 32],
                    browser_binding: [2; 32],
                },
                ProtocolSecret::new(b"synthetic-app-code".to_vec()),
            )
            .await
            .unwrap();
        GitConnectionRepository::read(self.first.as_ref(), self.authority.clone(), id)
            .await
            .unwrap()
    }
    async fn webhook(
        &self,
        change: InstallationChange,
        delivery: &str,
        hash: [u8; 32],
    ) -> Result<(), TenancyFailure> {
        GitLifecycleService {
            app_id: 7,
            verifier: Arc::new(FixtureWebhook { change }),
            repository: Arc::new(LifecyclePlan {
                p: self.first.clone(),
            }),
        }
        .handle(
            CorrelationId::generate(),
            delivery,
            "installation_repositories",
            "synthetic-verified-proof",
            b"synthetic lifecycle",
            hash,
        )
        .await
    }
}

struct LifecyclePlan {
    p: Arc<PostgresPersistence>,
}
impl GitLifecycleRepository for LifecyclePlan {
    fn routes<'a>(
        &'a self,
        observation: &'a VerifiedGitLifecycle,
        after: Option<GitLifecycleRoute>,
    ) -> BoxFuture<'a, Result<linex_application::Page<GitLifecycleRoute>, TenancyFailure>> {
        Box::pin(async move {
            let mut tx = crate::context::begin_github_routes(&self.p.pool, observation)
                .await
                .map_err(|_| TenancyFailure::Unavailable)?;
            // The small fixture proves index eligibility, including both exact
            // installation keys; the 1,000-repo test exercises normal costing.
            tx.execute("SET LOCAL enable_seqscan=off")
                .await
                .map_err(|_| TenancyFailure::Unavailable)?;
            let mut query = sqlx::QueryBuilder::<sqlx::Postgres>::new("EXPLAIN (COSTS OFF) ");
            query.push(crate::github_connections::ROUTE_QUERY);
            let plan: Vec<String> = query
                .build_query_scalar()
                .bind(observation.app_id())
                .bind(observation.installation_id())
                .bind(after.map(|route| route.organization_id.as_uuid()))
                .bind(after.map(|route| route.connection_id.as_uuid()))
                .fetch_all(&mut *tx)
                .await
                .map_err(|_| TenancyFailure::Unavailable)?;
            assert!(
                plan.iter()
                    .any(|line| line.contains("github_installation_routes_lookup"))
            );
            assert!(plan.iter().any(|line| line.contains("Index Cond:")
                && line.contains("app_id")
                && line.contains("installation_id")));
            tx.rollback()
                .await
                .map_err(|_| TenancyFailure::Unavailable)?;
            self.p.routes(observation, after).await
        })
    }
    fn apply(
        &self,
        scope: GitLifecycleScope,
        decision: GitInvalidation,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        self.p.apply(scope, decision)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
async fn postgres_m3_3_contract() {
    let fixture = GitFixture::new().await;
    let connection = fixture.connect(103).await;
    assert_eq!(
        connection.state,
        linex_application::git_connections::state::GitConnectionState::Active
    );
    assert_eq!(connection.account_id, Some(88));
    assert!(matches!(
        GitConnectionRepository::read(
            fixture.second.as_ref(),
            fixture.other.clone(),
            connection.id
        )
        .await,
        Err(TenancyFailure::NotFound)
    ));
    discovery_contract(&fixture, &connection).await;
    unverified_installation_budget_contract(&fixture).await;
    authorization_claim_contract(&fixture, &connection).await;
    query_plan_contract(&fixture).await;
    revoked_owner_during_provider_response(&fixture).await;
    lifecycle_contract(&fixture, &connection).await;
    fixture.first.close().await;
    fixture.second.close().await;
}

async fn unverified_installation_budget_contract(f: &GitFixture) {
    let command = GitFixture::command(
        GitAuthorizationMode::Connect {
            id: ProviderConnectionId::generate(),
            installation_id: 123,
            display_name: "Unverified guess".to_owned(),
        },
        110,
    );
    f.first
        .start_authorization(f.other.clone(), command)
        .await
        .unwrap();
    let mut tx = crate::connections::begin(f.second.as_ref(), &f.other)
        .await
        .unwrap();
    let visible:i64=sqlx::query_scalar("SELECT count(*) FROM linex.github_installation_budgets WHERE app_id=7 AND installation_id=123").fetch_one(&mut *tx).await.unwrap();
    assert_eq!(
        visible, 0,
        "a guessed installation cannot read another tenant's budget"
    );
    let actor_budgets:Vec<i64>=sqlx::query_scalar("SELECT github_user_id FROM linex.github_app_user_budgets WHERE app_id=7 ORDER BY github_user_id").fetch_all(&mut *tx).await.unwrap();
    assert_eq!(actor_budgets, [40_003]);
    let affected=sqlx::query("UPDATE linex.github_installation_budgets SET remaining=0 WHERE app_id=7 AND installation_id=123").execute(&mut *tx).await.unwrap();
    assert_eq!(affected.rows_affected(), 0);
    let guessed_routes:i64=sqlx::query_scalar("SELECT count(*) FROM linex.github_installation_routes WHERE app_id=7 AND installation_id=123").fetch_one(&mut *tx).await.unwrap();
    assert_eq!(guessed_routes, 0);
    tx.rollback().await.unwrap();
}

async fn query_plan_contract(f: &GitFixture) {
    let service = Arc::new(GitConnectionService {
        app_id: 7,
        repository: f.first.clone(),
        factory: Arc::new(FixtureFactory {
            repository_count: Some(1000),
            pause: None,
        }),
        encryption: f.service.encryption.clone(),
        policy: f.service.policy,
        random: f.service.random.clone(),
        callback_url: f.service.callback_url.clone(),
    });
    let id = ProviderConnectionId::generate();
    let command = GitFixture::command(
        GitAuthorizationMode::Connect {
            id,
            installation_id: 124,
            display_name: "Large selected installation".to_owned(),
        },
        111,
    );
    let op = command.id;
    f.first
        .start_authorization(f.authority.clone(), command)
        .await
        .unwrap();
    service
        .complete_authorization(
            f.authority.clone(),
            id,
            op,
            GitProtocolHashes {
                state: [1; 32],
                browser_binding: [2; 32],
            },
            ProtocolSecret::new(b"synthetic-large-code".to_vec()),
        )
        .await
        .unwrap();
    let page = f
        .first
        .repositories(
            f.authority.clone(),
            id,
            Some(500),
            25,
            Some(Revision::new(2).unwrap()),
        )
        .await
        .unwrap();
    assert_eq!(page.page.items.len(), 25);
    assert_eq!(page.page.items[0].repository.resource.id.as_str(), "501");
    assert_eq!(page.page.items[24].repository.resource.id.as_str(), "525");
    assert!(page.page.has_more);
    let mut statistics = migration_connection(&f.migration_url).await;
    statistics
        .execute("ANALYZE linex.github_repositories")
        .await
        .unwrap();
    let mut tx = crate::connections::begin(f.second.as_ref(), &f.authority)
        .await
        .unwrap();
    let plan:Vec<String>=sqlx::query_scalar("EXPLAIN (ANALYZE,COSTS OFF) SELECT external_id,display_name,default_branch,archived,disabled,health,latest_operation_id,checked_at,invalidated_at FROM linex.github_repositories WHERE organization_id=$1 AND connection_id=$2 AND external_id>$3 ORDER BY external_id LIMIT 25")
        .bind(f.authority.organization_id().unwrap().as_uuid()).bind(id.as_uuid()).bind(500_i64).fetch_all(&mut *tx).await.unwrap();
    let plan = plan.join("\n");
    assert!(
        plan.contains("github_repositories_pkey"),
        "tenant keyset page must use its compound index"
    );
    assert!(plan.contains("rows=25"));
    tx.rollback().await.unwrap();
}

async fn owner_for(
    p: &PostgresPersistence,
    user: UserId,
    org: OrganizationId,
) -> linex_application::OrganizationOwnerContext {
    let user =
        AuthenticatedUserContext::from_authenticated_session(user, CorrelationId::generate());
    authorize_organization_owner(
        authorize_organization_member(
            user,
            org,
            p.membership_authorization(user, org).await.unwrap(),
        )
        .unwrap(),
    )
    .unwrap()
}

async fn revoked_owner_during_provider_response(f: &GitFixture) {
    use linex_application::connections::ConnectionAuthority;
    use linex_application::git_connections::state::{GitConnectionState, GitHealthCode};
    let (owner, other, membership, connection) = revocation_setup(f).await;
    let check = f
        .first
        .request_check(
            ConnectionAuthority::Owner(owner),
            connection,
            456,
            Revision::new(2).unwrap(),
            test_idempotency(115),
        )
        .await
        .unwrap();
    let pause = Pause {
        entered: Arc::new(tokio::sync::Notify::new()),
        release: Arc::new(tokio::sync::Notify::new()),
    };
    let service = Arc::new(GitConnectionService {
        app_id: 7,
        repository: f.first.clone(),
        factory: Arc::new(FixtureFactory {
            repository_count: None,
            pause: Some(pause.clone()),
        }),
        encryption: f.service.encryption.clone(),
        policy: f.service.policy,
        random: f.service.random.clone(),
        callback_url: f.service.callback_url.clone(),
    });
    let delayed =
        tokio::spawn(service.run_check(ConnectionAuthority::Owner(owner), connection, check.id));
    tokio::time::timeout(Duration::from_secs(5), pause.entered.notified())
        .await
        .unwrap();
    f.second
        .change_membership_as_owner(
            other,
            membership,
            Revision::new(1).unwrap(),
            OrganizationRole::Member,
        )
        .await
        .unwrap();
    pause.release.notify_one();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), delayed)
            .await
            .unwrap()
            .unwrap(),
        Err(TenancyFailure::Forbidden)
    );
    let canceled = f
        .second
        .operation(ConnectionAuthority::Owner(other), connection, check.id)
        .await
        .unwrap();
    assert_eq!(
        canceled.state,
        linex_application::connections::ConnectionOperationState::Canceled
    );
    assert_eq!(canceled.health, GitHealthCode::Forbidden);
    let repositories = f
        .second
        .repositories(
            ConnectionAuthority::Owner(other),
            connection,
            None,
            25,
            None,
        )
        .await
        .unwrap();
    assert!(
        repositories
            .page
            .items
            .iter()
            .all(|repository| repository.health != GitHealthCode::Ready)
    );
    assert_eq!(
        GitConnectionRepository::read(
            f.second.as_ref(),
            ConnectionAuthority::Owner(other),
            connection
        )
        .await
        .unwrap()
        .state,
        GitConnectionState::Active
    );
}

async fn revocation_setup(
    f: &GitFixture,
) -> (
    linex_application::OrganizationOwnerContext,
    linex_application::OrganizationOwnerContext,
    MembershipId,
    ProviderConnectionId,
) {
    use linex_application::{AddMembershipCommand, connections::ConnectionAuthority};
    let organization = OrganizationId::generate();
    let creation = f
        .first
        .create_organization(
            f.administrator,
            CreateOrganizationCommand {
                organization_id: organization,
                display_name: OrganizationName::new("Delayed authority test").unwrap(),
                first_membership_id: MembershipId::generate(),
                first_owner_email: NormalizedEmail::new("github-owner@example.invalid").unwrap(),
                idempotency: test_idempotency(112),
            },
        )
        .await
        .unwrap();
    let owner = owner_for(f.first.as_ref(), f.authority.actor(), organization).await;
    f.first
        .add_membership_as_owner(
            owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("github-other@example.invalid").unwrap(),
                role: OrganizationRole::Owner,
                idempotency: test_idempotency(113),
            },
        )
        .await
        .unwrap();
    let other = owner_for(f.second.as_ref(), f.other.actor(), organization).await;
    let connection = ProviderConnectionId::generate();
    let command = GitFixture::command(
        GitAuthorizationMode::Connect {
            id: connection,
            installation_id: 125,
            display_name: "Delayed metadata result".to_owned(),
        },
        114,
    );
    let attempt = command.id;
    f.first
        .start_authorization(ConnectionAuthority::Owner(owner), command)
        .await
        .unwrap();
    f.service
        .clone()
        .complete_authorization(
            ConnectionAuthority::Owner(owner),
            connection,
            attempt,
            GitProtocolHashes {
                state: [1; 32],
                browser_binding: [2; 32],
            },
            ProtocolSecret::new(b"synthetic-delayed-code".to_vec()),
        )
        .await
        .unwrap();
    (owner, other, creation.first_owner.id, connection)
}

async fn authorization_claim_contract(
    f: &GitFixture,
    c: &linex_application::git_connections::state::GitConnectionRecord,
) {
    let command = GitFixture::command(
        GitAuthorizationMode::Refresh {
            id: c.id,
            expected: c.revision,
        },
        106,
    );
    let op = command.id;
    f.first
        .start_authorization(f.authority.clone(), command)
        .await
        .unwrap();
    assert!(
        f.first
            .authorization_material(f.other.clone(), c.id, op)
            .await
            .is_err()
    );
    assert!(
        f.first
            .claim_authorization(
                f.authority.clone(),
                c.id,
                op,
                GitProtocolHashes {
                    state: [9; 32],
                    browser_binding: [2; 32]
                }
            )
            .await
            .is_err()
    );
    let (one, two) = tokio::join!(
        f.first.claim_authorization(
            f.authority.clone(),
            c.id,
            op,
            GitProtocolHashes {
                state: [1; 32],
                browser_binding: [2; 32]
            }
        ),
        f.second.claim_authorization(
            f.authority.clone(),
            c.id,
            op,
            GitProtocolHashes {
                state: [1; 32],
                browser_binding: [2; 32]
            }
        )
    );
    assert_ne!(one.is_ok(), two.is_ok());
    let claim = one.or(two).unwrap();
    assert!(
        f.first
            .authorization_material(f.authority.clone(), c.id, op)
            .await
            .is_err()
    );
    let scope = ResourceScope {
        organization_id: f.authority.organization_id().unwrap(),
        connection_id: c.id,
        namespace: ExternalId::new("123").unwrap(),
    };
    assert!(
        f.first
            .recheck(
                f.authority.clone(),
                claim.lease.clone(),
                &scope,
                &InstallationRequestTarget::VerifyInstallation
            )
            .await
            .is_ok()
    );
    expire_authorization(f, c, op, claim.lease, scope).await;
}

async fn expire_authorization(
    f: &GitFixture,
    c: &linex_application::git_connections::state::GitConnectionRecord,
    op: ConnectionOperationId,
    lease: linex_application::git_connections::state::GitLease,
    scope: ResourceScope,
) {
    let mut migration = migration_connection(&f.migration_url).await;
    let mut migration = migration.begin().await.unwrap();
    migration
        .execute("ALTER TABLE linex.github_connection_operations DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let cleared:bool=sqlx::query_scalar("SELECT algorithm IS NULL AND key_version IS NULL AND nonce IS NULL AND ciphertext IS NULL FROM linex.github_connection_operations WHERE id=$1").bind(op.as_uuid()).fetch_one(&mut *migration).await.unwrap();
    assert!(cleared);
    sqlx::query("UPDATE linex.github_connection_operations SET expires_at=created_at+interval '1 microsecond' WHERE id=$1").bind(op.as_uuid()).execute(&mut *migration).await.unwrap();
    migration
        .execute("ALTER TABLE linex.github_connection_operations ENABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    migration.commit().await.unwrap();
    assert!(
        f.second
            .recheck(
                f.authority.clone(),
                lease,
                &scope,
                &InstallationRequestTarget::VerifyInstallation
            )
            .await
            .is_err()
    );
    let terminal = f
        .first
        .operation(f.authority.clone(), c.id, op)
        .await
        .unwrap();
    assert!(terminal.state.terminal());
}

async fn lifecycle_contract(
    f: &GitFixture,
    c: &linex_application::git_connections::state::GitConnectionRecord,
) {
    let pending = f
        .first
        .request_check(
            f.authority.clone(),
            c.id,
            456,
            c.revision,
            test_idempotency(107),
        )
        .await
        .unwrap();
    let lease = f
        .first
        .claim_check(f.authority.clone(), c.id, pending.id)
        .await
        .unwrap()
        .unwrap();
    let removed = InstallationChange::RepositoriesRemoved(vec![ExternalId::new("456").unwrap()]);
    let delivery = "10000000-0000-4000-8000-000000000001";
    f.webhook(removed.clone(), delivery, [4; 32]).await.unwrap();
    f.webhook(removed.clone(), delivery, [4; 32]).await.unwrap();
    assert_eq!(
        f.webhook(removed, delivery, [5; 32]).await,
        Err(TenancyFailure::InvalidInput)
    );
    let resource = ResourceScope {
        organization_id: f.authority.organization_id().unwrap(),
        connection_id: c.id,
        namespace: ExternalId::new("123").unwrap(),
    };
    assert!(
        f.second
            .recheck(
                f.authority.clone(),
                lease,
                &resource,
                &InstallationRequestTarget::InspectRepository(ExternalId::new("456").unwrap())
            )
            .await
            .is_err()
    );
    let repositories = f
        .first
        .repositories(f.authority.clone(), c.id, None, 10, None)
        .await
        .unwrap();
    assert_eq!(
        repositories.page.items[0].health,
        linex_application::git_connections::state::GitHealthCode::Removed
    );
    assert!(repositories.page.items[1].invalidated_at.is_none());
    assert!(
        f.first
            .request_check(
                f.authority.clone(),
                c.id,
                456,
                c.revision,
                test_idempotency(108)
            )
            .await
            .is_err()
    );
    let remaining = f
        .first
        .request_check(
            f.authority.clone(),
            c.id,
            457,
            c.revision,
            test_idempotency(109),
        )
        .await
        .unwrap();
    f.service
        .clone()
        .run_check(f.authority.clone(), c.id, remaining.id)
        .await
        .unwrap();
    suspended_lifecycle_contract(f, c).await;
}

async fn suspended_lifecycle_contract(
    f: &GitFixture,
    c: &linex_application::git_connections::state::GitConnectionRecord,
) {
    let mut migration = migration_connection(&f.migration_url).await;
    let mut suspended = migration.begin().await.unwrap();
    suspended
        .execute("ALTER TABLE linex.organizations DISABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    let affected=sqlx::query("UPDATE linex.organizations SET lifecycle_state='suspended',suspended_at=clock_timestamp(),revision=revision+1 WHERE id=$1").bind(f.authority.organization_id().unwrap().as_uuid()).execute(&mut *suspended).await.unwrap();
    assert_eq!(affected.rows_affected(), 1);
    suspended
        .execute("ALTER TABLE linex.organizations ENABLE ROW LEVEL SECURITY")
        .await
        .unwrap();
    suspended.commit().await.unwrap();
    f.webhook(
        InstallationChange::Suspended,
        "10000000-0000-4000-8000-000000000002",
        [6; 32],
    )
    .await
    .unwrap();
    assert_eq!(fixture_projection(&mut migration, c.id).await.0, "invalid");
    f.webhook(
        InstallationChange::RequiresVerification,
        "10000000-0000-4000-8000-000000000003",
        [7; 32],
    )
    .await
    .unwrap();
    let (state, audits) = fixture_projection(&mut migration, c.id).await;
    assert_eq!(state, "invalid");
    assert_eq!(audits, 3);
}

async fn fixture_projection(
    migration: &mut PgConnection,
    id: ProviderConnectionId,
) -> (String, i64) {
    // Offline fixture inspection is rolled back before runtime work resumes.
    let mut tx = migration.begin().await.unwrap();
    tx.execute("ALTER TABLE linex.github_connections DISABLE ROW LEVEL SECURITY; ALTER TABLE linex.audit_events DISABLE ROW LEVEL SECURITY").await.unwrap();
    let state = sqlx::query_scalar("SELECT state FROM linex.github_connections WHERE id=$1")
        .bind(id.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let audits=sqlx::query_scalar("SELECT count(*) FROM linex.audit_events WHERE target_id=$1 AND actor_type='system' AND actor_system='manager'").bind(id.as_uuid()).fetch_one(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();
    (state, audits)
}

async fn discovery_contract(
    fixture: &GitFixture,
    connection: &linex_application::git_connections::state::GitConnectionRecord,
) {
    let page = fixture
        .first
        .repositories(
            fixture.authority.clone(),
            connection.id,
            None,
            1,
            Some(connection.revision),
        )
        .await
        .unwrap();
    assert!(page.page.has_more);
    assert_eq!(page.page.items[0].repository.resource.id.as_str(), "456");
    let next = fixture
        .first
        .repositories(
            fixture.authority.clone(),
            connection.id,
            Some(456),
            10,
            Some(page.revision),
        )
        .await
        .unwrap();
    assert!(!next.page.has_more);
    assert_eq!(next.page.items.len(), 1);
    assert_eq!(next.page.items[0].repository.resource.id.as_str(), "457");
    assert!(
        fixture
            .first
            .request_check(
                fixture.authority.clone(),
                connection.id,
                458,
                connection.revision,
                test_idempotency(104)
            )
            .await
            .is_err()
    );
    let check = fixture
        .first
        .request_check(
            fixture.authority.clone(),
            connection.id,
            456,
            connection.revision,
            test_idempotency(105),
        )
        .await
        .unwrap();
    fixture
        .service
        .clone()
        .run_check(fixture.authority.clone(), connection.id, check.id)
        .await
        .unwrap();
    assert_eq!(
        fixture
            .first
            .operation(fixture.authority.clone(), connection.id, check.id)
            .await
            .unwrap()
            .health,
        linex_application::git_connections::state::GitHealthCode::Ready
    );
    assert_eq!(
        fixture
            .first
            .request_check(
                fixture.authority.clone(),
                connection.id,
                456,
                connection.revision,
                test_idempotency(105)
            )
            .await
            .unwrap()
            .id,
        check.id
    );
}
