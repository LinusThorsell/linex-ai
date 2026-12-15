use std::{fmt, sync::Arc};

use linex_application::{Clock, SystemClock, connections::CredentialEncryption};
use linex_manager::{
    auth::AuthState,
    config::{ConfigError, Environment, GitHubOAuthMode, ManagerConfig, MigrationConfig},
    database::PostgresReadinessProbe,
    http::{
        browser_security::BrowserSecurityPolicy,
        health::{ReadinessProbe, UnavailableDatabaseProbe},
        request_context::ProxyPolicy,
        router_with_provider_ingress,
    },
    openapi, shutdown, telemetry,
};
use linex_persistence_postgres::{
    ConnectionSecurity, MigrationDatabaseOptions, PersistenceError, PostgresMigrator,
    PostgresPersistence, RuntimeDatabaseOptions, RuntimePoolConfig, SessionPolicy,
};
use linex_provider_github::{GitHubOAuthAdapter, GitHubOAuthEndpoints};

mod key_lifecycle;
mod provider_outbox;
mod task_jobs;

#[derive(Debug)]
enum StartupError {
    Configuration(ConfigError),
    Persistence(PersistenceError),
    Telemetry(telemetry::TelemetryError),
    Bind,
    Serve,
    OpenApi,
    Authentication,
    Encryption,
    KeyLifecycle(linex_application::key_lifecycle::KeyLifecycleFailure),
    ObjectStorage,
    PlaneIngestion,
    InvalidCommand,
}

impl fmt::Display for StartupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration(error) => fmt::Display::fmt(error, formatter),
            Self::Persistence(error)
                if error.kind() == linex_persistence_postgres::PersistenceErrorKind::AbandonedMigrationHistory =>
            {
                formatter.write_str(
                    "PostgreSQL operation failed: abandoned_migration_history. This database has the disposable pre-M2R migration history and cannot be upgraded in place. Do not edit linex._sqlx_migrations. If this is the fixed local linex-dev stack and its data is disposable, resolve the exact reset target and follow docs/development/local-stack.md before running the explicitly confirmed make reset-local workflow",
                )
            }
            Self::Persistence(error) => fmt::Display::fmt(error, formatter),
            Self::Telemetry(error) => fmt::Display::fmt(error, formatter),
            Self::Bind => formatter.write_str("HTTP listener could not bind"),
            Self::Serve => formatter.write_str("HTTP server stopped unexpectedly"),
            Self::OpenApi => formatter.write_str("OpenAPI generation failed"),
            Self::Authentication => formatter.write_str("authentication service could not start"),
            Self::Encryption => formatter.write_str("credential encryption keyring unavailable"),
            Self::KeyLifecycle(error) => fmt::Display::fmt(error, formatter),
            Self::ObjectStorage => formatter.write_str("private object storage configuration is invalid"),
            Self::PlaneIngestion => formatter.write_str("Plane ingestion configuration is invalid"),
            Self::InvalidCommand => {
                formatter.write_str("expected serve, migrate, openapi, or key-lifecycle check-mounted|start|status|resume|retire")
            }
        }
    }
}

impl From<ConfigError> for StartupError {
    fn from(value: ConfigError) -> Self {
        Self::Configuration(value)
    }
}

impl From<PersistenceError> for StartupError {
    fn from(value: PersistenceError) -> Self {
        Self::Persistence(value)
    }
}

impl From<linex_application::key_lifecycle::KeyLifecycleFailure> for StartupError {
    fn from(error: linex_application::key_lifecycle::KeyLifecycleFailure) -> Self {
        Self::KeyLifecycle(error)
    }
}

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("linex-manager startup failed: {error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), StartupError> {
    let mut arguments = std::env::args_os();
    let _program = arguments.next();
    let command = arguments.next().unwrap_or_else(|| "serve".into());
    if command == "key-lifecycle" {
        let arguments = arguments
            .map(|argument| {
                argument
                    .into_string()
                    .map_err(|_| StartupError::InvalidCommand)
            })
            .collect::<Result<_, _>>()?;
        return key_lifecycle::command(arguments).await;
    }
    if arguments.next().is_some() {
        return Err(StartupError::InvalidCommand);
    }
    match command.to_str() {
        Some("openapi") => {
            let document = openapi::canonical_json().map_err(|_| StartupError::OpenApi)?;
            print!("{document}");
            Ok(())
        }
        Some("serve") => serve().await,
        Some("migrate") => migrate().await,
        _ => Err(StartupError::InvalidCommand),
    }
}

async fn serve() -> Result<(), StartupError> {
    let loaded = ManagerConfig::from_process_environment()?;
    telemetry::init(&loaded.config.runtime.log_filter).map_err(StartupError::Telemetry)?;
    for warning in &loaded.warnings {
        tracing::warn!(target: "linex_manager", setting = warning.setting(), "unknown_configuration_setting");
    }
    let started_at = SystemClock.now();
    tracing::info!(target: "linex_manager", started_at = %started_at, "manager_starting");

    let objects = loaded
        .config
        .s3
        .as_ref()
        .map(linex_manager::object_storage::S3WebhookStore::new)
        .transpose()
        .map_err(|_| StartupError::ObjectStorage)?
        .map(Arc::new);
    let persistence = runtime_persistence(
        &loaded.config,
        objects.is_some() && loaded.config.encryption.is_some(),
    )?;
    let keyring = key_lifecycle::startup_keyring(&loaded.config, persistence.as_deref()).await?;
    let key_versions = keyring.as_ref().map_or_else(Vec::new, |k| k.key_versions());
    let database_probe: Arc<dyn ReadinessProbe> = persistence.as_ref().map_or_else(
        || Arc::new(UnavailableDatabaseProbe) as Arc<dyn ReadinessProbe>,
        |persistence| {
            Arc::new(
                PostgresReadinessProbe::from_shared(persistence.clone())
                    .with_key_versions(key_versions.clone()),
            ) as Arc<dyn ReadinessProbe>
        },
    );
    let (stop_background, stopped) = tokio::sync::watch::channel(false);
    let mut auth_state = authentication_state(
        &loaded.config,
        persistence.clone(),
        keyring.as_ref(),
        stopped.clone(),
    )?;
    let github_lifecycle = connection_services(
        &loaded.config,
        persistence.as_ref(),
        keyring.as_ref(),
        &mut auth_state,
    )?;
    let proxy_policy = ProxyPolicy::new(loaded.config.runtime.trusted_proxy_cidrs.clone());
    let browser_security = if loaded.config.runtime.environment.is_production() {
        BrowserSecurityPolicy::production()
    } else {
        BrowserSecurityPolicy::development()
    };
    let plane_webhook =
        plane_webhook_state(persistence.as_ref(), keyring.as_ref(), objects.as_ref());
    let ingestion_processor = plane_ingestion_processor(
        &loaded.config,
        persistence.as_ref(),
        keyring.as_ref(),
        objects.as_ref(),
    )?;
    let app = router_with_provider_ingress(
        database_probe,
        proxy_policy,
        auth_state,
        browser_security,
        github_lifecycle,
        plane_webhook,
    );
    let listener = tokio::net::TcpListener::bind(loaded.config.runtime.bind_addr)
        .await
        .map_err(|_| StartupError::Bind)?;
    let service = app.into_make_service_with_connect_info::<std::net::SocketAddr>();
    let rotation = persistence
        .as_ref()
        .zip(keyring)
        .map(|(repository, keyring)| {
            tokio::spawn(key_lifecycle::run(
                repository.clone(),
                keyring,
                loaded
                    .config
                    .platform_admin_github_ids
                    .iter()
                    .copied()
                    .collect(),
                stopped.clone(),
            ))
        });
    let background = start_background_tasks(persistence, ingestion_processor, stopped.clone());
    let server = axum::serve(listener, service).with_graceful_shutdown(async move {
        shutdown::signal().await;
        let _ = stop_background.send(true);
    });
    let result = shutdown::drain_http(std::future::IntoFuture::into_future(server), stopped).await;
    for processor in background.into_iter().flatten() {
        let _ = processor.await;
    }
    if let Some(rotation) = rotation {
        let _ = rotation.await;
    }
    result.map_err(|_| StartupError::Serve)
}

fn start_background_tasks(
    persistence: Option<Arc<PostgresPersistence>>,
    ingestion: Option<linex_application::plane_ingestion::PlaneDeliveryProcessor>,
    stop: tokio::sync::watch::Receiver<bool>,
) -> [Option<tokio::task::JoinHandle<()>>; 4] {
    [
        persistence
            .clone()
            .map(|repository| tokio::spawn(task_jobs::run(repository, stop.clone()))),
        persistence
            .clone()
            .map(|repository| tokio::spawn(provider_outbox::run(repository, stop.clone()))),
        persistence
            .map(|repository| tokio::spawn(task_jobs::reconcile_codex(repository, stop.clone()))),
        ingestion.map(|processor| tokio::spawn(run_plane_ingestion(processor, stop))),
    ]
}

fn runtime_persistence(
    config: &ManagerConfig,
    ingestion_available: bool,
) -> Result<Option<Arc<PostgresPersistence>>, StartupError> {
    let Some(runtime_url) = config.database.runtime_url.as_ref() else {
        return Ok(None);
    };
    let security = connection_security(config.runtime.environment);
    let options = runtime_url.expose_secret(|url| RuntimeDatabaseOptions::parse(url, security))?;
    let pool_config = RuntimePoolConfig::new(config.database.max_connections)?;
    let session_policy = SessionPolicy::new(
        config.session.inactivity_timeout,
        config.session.absolute_lifetime,
    )?;
    let mut settings_defaults = linex_domain::SettingsDefaults::v1(
        config.defaults.script_timeout_min_seconds,
        config.defaults.script_timeout_max_seconds,
    );
    settings_defaults.retention_days = config.defaults.artifact_retention_days;
    settings_defaults.concurrency = u16::from(config.defaults.project_concurrency);
    let persistence = PostgresPersistence::connect_lazy_with_session_policy(
        options,
        pool_config,
        session_policy,
    )?
    .with_project_settings(
        settings_defaults,
        Arc::new(linex_manager::script_syntax::BashSyntaxValidator::default()),
    )
    .with_plane_ingestion(ingestion_available);
    Ok(Some(Arc::new(persistence)))
}

fn plane_ingestion_processor(
    config: &ManagerConfig,
    persistence: Option<&Arc<PostgresPersistence>>,
    keyring: Option<&Arc<linex_manager::encryption::Keyring>>,
    objects: Option<&Arc<linex_manager::object_storage::S3WebhookStore>>,
) -> Result<Option<linex_application::plane_ingestion::PlaneDeliveryProcessor>, StartupError> {
    Ok(match (persistence, keyring, objects) {
        (Some(repository), Some(encryption), Some(objects)) => {
            let rate_policy = linex_provider_plane::PlaneAdapter::rate_policy(
                config.defaults.plane_critical_reserve,
            )
            .map_err(|_| StartupError::PlaneIngestion)?;
            Some(linex_application::plane_ingestion::PlaneDeliveryProcessor {
                queue: repository.clone(),
                eligibility: Arc::new(
                    linex_application::plane_ingestion::PlaneEligibilityService {
                        repository: repository.clone(),
                        encryption: encryption.clone(),
                        factory: Arc::new(linex_provider_plane::PlaneFactory),
                        rate_policy,
                    },
                ),
                objects: objects.clone(),
            })
        }
        _ => None,
    })
}

async fn run_plane_ingestion(
    processor: linex_application::plane_ingestion::PlaneDeliveryProcessor,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let mut interval = tokio::time::interval(std::time::Duration::from_secs(2));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            biased;
            _ = shutdown.changed() => return,
            _ = interval.tick() => {}
        }
        tokio::select! {
            biased;
            _ = shutdown.changed() => return,
            result = processor.poll_once() => {
                if let Err(error) = result {
                    tracing::debug!(target: "linex_manager", category = ?error, "plane_ingestion_poll_failed");
                }
            }
        }
    }
}

fn plane_webhook_state(
    persistence: Option<&Arc<PostgresPersistence>>,
    keyring: Option<&Arc<linex_manager::encryption::Keyring>>,
    objects: Option<&Arc<linex_manager::object_storage::S3WebhookStore>>,
) -> Option<linex_manager::http::plane_webhook::PlaneWebhookState> {
    match (persistence, keyring) {
        (Some(repository), Some(encryption)) => {
            Some(linex_manager::http::plane_webhook::PlaneWebhookState {
                rate_limiter: repository.clone(),
                ingestion: objects.map(|objects| {
                    Arc::new(linex_application::plane_ingestion::PlaneIngestionService {
                        routing: repository.clone(),
                        repository: repository.clone(),
                        encryption: encryption.clone(),
                        verifier: Arc::new(linex_provider_plane::PlaneSetupWebhookVerifier),
                        objects: objects.clone(),
                        random: Arc::new(linex_manager::auth::OsSecureRandom),
                    })
                }),
                service: Arc::new(
                    linex_application::project_setup::webhook::ProjectWebhookService {
                        repository: repository.clone(),
                        encryption: encryption.clone(),
                        verifier: Arc::new(linex_provider_plane::PlaneSetupWebhookVerifier),
                    },
                ),
            })
        }
        _ => None,
    }
}

fn project_setup_state(
    config: &ManagerConfig,
    persistence: &Arc<PostgresPersistence>,
    encryption: &Arc<linex_manager::encryption::Keyring>,
) -> Result<linex_manager::http::project_setup::ProjectSetupState, StartupError> {
    Ok(linex_manager::http::project_setup::ProjectSetupState {
        repository: persistence.clone(),
        platform_repository: persistence.clone(),
        webhooks: persistence.clone(),
        platform_webhooks: persistence.clone(),
        encryption: encryption.clone(),
        public_url: config.runtime.public_url.to_string(),
        ingestion_available: config.s3.is_some(),
        service: Arc::new(
            linex_application::project_setup::service::ProjectSetupService {
                repository: persistence.clone(),
                encryption: encryption.clone(),
                factory: Arc::new(linex_provider_plane::PlaneFactory),
                github_factory: None,
                github_rate_policy: linex_provider_github::GitHubAppFactory::default_rate_policy(),
                plane_rate_policy: linex_provider_plane::PlaneAdapter::rate_policy(
                    config.defaults.plane_critical_reserve,
                )
                .map_err(|_| StartupError::Encryption)?,
                random: Arc::new(linex_manager::auth::OsSecureRandom),
            },
        ),
    })
}

fn connection_services(
    config: &ManagerConfig,
    persistence: Option<&Arc<PostgresPersistence>>,
    keyring: Option<&Arc<linex_manager::encryption::Keyring>>,
    auth_state: &mut Option<AuthState>,
) -> Result<Option<linex_manager::http::github_lifecycle::GitLifecycleState>, StartupError> {
    if let (Some(auth), Some(persistence), Some(encryption)) =
        (auth_state.as_mut(), persistence, keyring)
    {
        auth.project_setup = Some(project_setup_state(config, persistence, encryption)?);
        auth.plane_connections = Some(Arc::new(
            linex_application::connections::service::ConnectionService {
                repository: persistence.clone(),
                gate: persistence.clone(),
                encryption: encryption.clone(),
                factory: Arc::new(linex_provider_plane::PlaneFactory),
                policy: linex_provider_plane::PlaneAdapter::rate_policy(
                    config.defaults.plane_critical_reserve,
                )
                .map_err(|_| StartupError::Encryption)?,
                random: Arc::new(linex_manager::auth::OsSecureRandom),
            },
        ));
    }
    let github_lifecycle =
        if let (Some(persistence), Some(github)) = (persistence, config.github_app.as_ref()) {
            let verifier = github
                .app_webhook_secret
                .expose_secret(|secret| {
                    linex_provider_github::GitHubAppWebhookVerifier::new(
                        github.app_id,
                        linex_application::ProtocolSecret::new(secret.as_bytes().to_vec()),
                    )
                })
                .map_err(|_| StartupError::Authentication)?;
            let factory = github
                .app_private_key
                .expose_secret(|key| {
                    github.client_secret.expose_secret(|secret| {
                        linex_provider_github::GitHubAppFactory::new(
                            github.app_id,
                            github.client_id.clone(),
                            linex_application::ProtocolSecret::new(secret.as_bytes().to_vec()),
                            linex_application::ProtocolSecret::new(key.to_vec()),
                            Arc::new(SystemClock),
                        )
                    })
                })
                .map_err(|_| StartupError::Authentication)?;
            let factory = Arc::new(factory);
            if let (Some(auth), Some(encryption)) = (auth_state.as_mut(), keyring) {
                if let Some(setup) = auth.project_setup.as_mut() {
                    Arc::get_mut(&mut setup.service)
                        .ok_or(StartupError::Authentication)?
                        .github_factory = Some(factory.clone());
                }
                let connections = Arc::new(
                    linex_application::git_connections::service::GitConnectionService {
                        app_id: i64::try_from(github.app_id)
                            .map_err(|_| StartupError::Authentication)?,
                        repository: persistence.clone(),
                        factory: factory.clone(),
                        encryption: encryption.clone(),
                        policy: linex_provider_github::GitHubAppFactory::default_rate_policy(),
                        random: Arc::new(linex_manager::auth::OsSecureRandom),
                        callback_url: config
                            .runtime
                            .public_url
                            .join("/api/v1/connections/github/callback")
                            .map_err(|_| StartupError::Authentication)?
                            .to_string(),
                    },
                );
                auth.github_discovery = Some(Arc::new(
                    linex_application::git_connections::discovery::GitDiscoveryService {
                        connections: connections.clone(),
                        repository: persistence.clone(),
                    },
                ));
                auth.github_connections = Some(connections);
            }
            Some(linex_manager::http::github_lifecycle::GitLifecycleState {
                rate_limiter: persistence.clone(),
                service: Arc::new(
                    linex_application::git_connections::lifecycle::GitLifecycleService {
                        app_id: i64::try_from(github.app_id)
                            .map_err(|_| StartupError::Authentication)?,
                        verifier: Arc::new(verifier),
                        repository: persistence.clone(),
                    },
                ),
            })
        } else {
            None
        };
    Ok(github_lifecycle)
}

fn authentication_state(
    config: &ManagerConfig,
    persistence: Option<Arc<PostgresPersistence>>,
    keyring: Option<&Arc<linex_manager::encryption::Keyring>>,
    stopped: tokio::sync::watch::Receiver<bool>,
) -> Result<Option<AuthState>, StartupError> {
    Ok(match (persistence, config.github_oauth.as_ref()) {
        (Some(persistence), Some(github)) => {
            let endpoints = match github.mode {
                GitHubOAuthMode::GitHub => GitHubOAuthEndpoints::github_com(),
                GitHubOAuthMode::Fake => GitHubOAuthEndpoints::non_production(
                    github
                        .authorize_url
                        .clone()
                        .ok_or(StartupError::Authentication)?,
                    github
                        .token_url
                        .clone()
                        .ok_or(StartupError::Authentication)?,
                    github.api_url.clone().ok_or(StartupError::Authentication)?,
                )
                .map_err(|_| StartupError::Authentication)?,
            };
            let provider = github
                .client_secret
                .expose_secret(|secret| {
                    GitHubOAuthAdapter::new(
                        github.client_id.clone(),
                        secret.to_owned(),
                        github.api_version.clone(),
                        endpoints,
                    )
                })
                .map_err(|_| StartupError::Authentication)?;
            let callback_url = config
                .runtime
                .public_url
                .join("/api/v1/auth/github/callback")
                .map_err(|_| StartupError::Authentication)?
                .to_string();
            let ui_completion_url = config
                .runtime
                .ui_url
                .join("/auth/complete")
                .map_err(|_| StartupError::Authentication)?
                .to_string();
            let mut auth = AuthState::new(
                persistence.clone(),
                Arc::new(provider),
                callback_url,
                ui_completion_url,
                config.runtime.ui_url.origin().ascii_serialization(),
                &config.session,
                &config.platform_admin_github_ids,
            )
            .map_err(|_| StartupError::Authentication)?;
            if let (Some(encryption), Some(keyring)) = (config.encryption.as_ref(), keyring) {
                auth.secrets = Some(linex_manager::http::secrets::SecretsApi {
                    repository: persistence.clone(),
                    encryption: keyring.clone(),
                    oci_checks: persistence.clone(),
                    registry: Arc::new(linex_manager::oci::RegistryClient),
                });
                auth.codex_credentials = Some(codex_api(
                    config,
                    persistence.clone(),
                    keyring,
                    stopped.clone(),
                )?);
                let mut tasks = linex_manager::http::tasks::TaskApi::new(persistence, encryption);
                tasks.close_streams_when(stopped);
                tasks.configure_plane_refresh(Arc::new(
                    linex_application::workflow::plane_refresh::BrowserPlaneRefreshService {
                        encryption: keyring.clone(),
                        factory: Arc::new(linex_provider_plane::PlaneFactory),
                        rate_policy: linex_provider_plane::PlaneAdapter::rate_policy(
                            config.defaults.plane_critical_reserve,
                        )
                        .map_err(|_| StartupError::PlaneIngestion)?,
                    },
                ));
                auth.tasks = Some(tasks);
            }
            Some(auth)
        }
        _ => None,
    })
}

fn codex_api(
    config: &ManagerConfig,
    repository: Arc<PostgresPersistence>,
    encryption: &Arc<linex_manager::encryption::Keyring>,
    stopped: tokio::sync::watch::Receiver<bool>,
) -> Result<linex_manager::http::codex_credentials::CodexApi, StartupError> {
    let executable = config.codex.as_ref().and_then(|codex| {
        Some(linex_manager::codex_auth::CodexExecutable {
            path: codex.auth_executable.clone()?,
            auth_directory: codex.auth_directory.clone()?,
            version: codex.cli_version.clone(),
        })
    });
    let device_available = executable.is_some();
    let provider = linex_manager::codex_auth::AuthAdapter::new(executable)
        .map_err(|_| StartupError::Authentication)?;
    provider.start_directory_cleanup(stopped.clone());
    Ok(linex_manager::http::codex_credentials::CodexApi::new(
        linex_application::codex_credentials::service::CodexCredentialService {
            repository,
            provider: Arc::new(provider),
            encryption: encryption.clone(),
        },
        stopped,
        device_available,
    ))
}

async fn migrate() -> Result<(), StartupError> {
    let config = MigrationConfig::from_process_environment()?;
    let security = connection_security(config.environment);
    let runtime = config
        .runtime_url
        .expose_secret(|url| RuntimeDatabaseOptions::parse(url, security))?;
    let migration = config
        .migration_url
        .expose_secret(|url| MigrationDatabaseOptions::parse(url, security))?;
    PostgresMigrator::new(migration, runtime).migrate().await?;
    Ok(())
}

const fn connection_security(environment: Environment) -> ConnectionSecurity {
    if environment.is_production() {
        ConnectionSecurity::Production
    } else {
        ConnectionSecurity::Local
    }
}
