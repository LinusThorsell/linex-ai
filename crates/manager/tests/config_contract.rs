use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use linex_manager::config::{
    ConfigErrorKind, Environment, EnvironmentSource, FileSecretReader, ManagerConfig,
    MigrationConfig, SecretReader,
};

#[derive(Clone, Debug, Default)]
struct MapEnvironment(BTreeMap<String, String>);

impl MapEnvironment {
    fn test() -> Self {
        Self::default().with("LINEX_ENVIRONMENT", "test")
    }

    fn production() -> Self {
        Self::default()
            .with("LINEX_ENVIRONMENT", "production")
            .with("LINEX_PUBLIC_URL", "https://manager.example.invalid")
            .with("LINEX_UI_URL", "https://manager.example.invalid")
            .with("LINEX_GITHUB_OAUTH_CLIENT_ID", "synthetic-client-id")
            .with("LINEX_GITHUB_OAUTH_CLIENT_SECRET", "synthetic-oauth-secret")
            .with("LINEX_GITHUB_API_VERSION", "2026-03-10")
            .with("LINEX_PLATFORM_ADMIN_GITHUB_IDS", "9001")
            .with(
                "LINEX_DATABASE_URL",
                "postgresql://manager@database.example.invalid/linex?sslmode=verify-full",
            )
            .with("LINEX_ENCRYPTION_ACTIVE_KEY_VERSION", "v1")
            .with("LINEX_ENCRYPTION_ACTIVE_KEY_FILE", "/secrets/encryption-v1")
    }

    fn with(mut self, name: &str, value: &str) -> Self {
        self.0.insert(name.to_owned(), value.to_owned());
        self
    }

    fn without(mut self, name: &str) -> Self {
        self.0.remove(name);
        self
    }
}

impl EnvironmentSource for MapEnvironment {
    fn entries(&self) -> Vec<(OsString, OsString)> {
        self.0
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .collect()
    }
}

#[derive(Clone, Debug)]
enum MockRead {
    Bytes(Vec<u8>),
    Oversized,
    Unreadable,
}

#[derive(Clone, Debug, Default)]
struct MockSecretReader(BTreeMap<PathBuf, MockRead>);

impl MockSecretReader {
    fn with(mut self, path: &str, value: impl Into<Vec<u8>>) -> Self {
        self.0
            .insert(PathBuf::from(path), MockRead::Bytes(value.into()));
        self
    }

    fn unreadable(mut self, path: &str) -> Self {
        self.0.insert(PathBuf::from(path), MockRead::Unreadable);
        self
    }

    fn oversized(mut self, path: &str) -> Self {
        self.0.insert(PathBuf::from(path), MockRead::Oversized);
        self
    }
}

impl SecretReader for MockSecretReader {
    fn read_bounded(&self, path: &Path, limit: usize) -> io::Result<Vec<u8>> {
        match self.0.get(path) {
            Some(MockRead::Bytes(bytes)) => Ok(bytes.clone()),
            Some(MockRead::Oversized) => Ok(vec![b'x'; limit + 1]),
            Some(MockRead::Unreadable) | None => {
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "synthetic"))
            }
        }
    }
}

fn production_reader() -> MockSecretReader {
    MockSecretReader::default().with(
        "/secrets/encryption-v1",
        b"synthetic-key-material-not-usable".to_vec(),
    )
}

fn assert_error(
    environment: &MapEnvironment,
    reader: &MockSecretReader,
    setting: &str,
    kind: ConfigErrorKind,
) {
    let error = ManagerConfig::load(environment, reader).expect_err("configuration must fail");
    assert_eq!(error.setting(), setting);
    assert_eq!(error.kind(), kind);
}

fn assert_migration_error(environment: &MapEnvironment, setting: &str, kind: ConfigErrorKind) {
    let error = MigrationConfig::load(environment, &MockSecretReader::default())
        .expect_err("migration configuration must fail");
    assert_eq!(error.setting(), setting);
    assert_eq!(error.kind(), kind);
}

#[test]
fn development_defaults_are_secure_and_deferred_families_stay_disabled() {
    let environment = MapEnvironment::default()
        .with("LINEX_ENVIRONMENT", "development")
        .with("LINEX_FUTUER_TYPO", "ignored-value");

    let loaded = ManagerConfig::load(&environment, &MockSecretReader::default()).unwrap();

    assert_eq!(loaded.config.runtime.environment, Environment::Development);
    assert_eq!(
        loaded.config.runtime.bind_addr.to_string(),
        "127.0.0.1:8080"
    );
    assert!(loaded.config.database.runtime_url.is_none());
    assert_eq!(loaded.config.database.max_connections, 10);
    assert!(loaded.config.s3.is_none());
    assert!(loaded.config.github_oauth.is_none());
    assert!(loaded.config.github_app.is_none());
    assert!(loaded.config.hetzner.is_none());
    assert!(loaded.config.encryption.is_none());
    assert!(loaded.config.codex.is_none());
    assert!(loaded.config.worker.is_none());
    assert_eq!(loaded.warnings.len(), 1);
    assert_eq!(loaded.warnings[0].setting(), "LINEX_FUTUER_TYPO");
}

#[test]
fn runtime_pool_bound_is_the_only_new_database_tuning_setting() {
    for (value, valid) in [
        ("1", true),
        ("10", true),
        ("100", true),
        ("0", false),
        ("101", false),
    ] {
        let environment = MapEnvironment::test().with("LINEX_DATABASE_MAX_CONNECTIONS", value);
        let result = ManagerConfig::load(&environment, &MockSecretReader::default());
        assert_eq!(result.is_ok(), valid, "unexpected result for {value}");
    }
}

#[test]
fn plane_critical_reserve_is_bounded_and_defaults_to_three() {
    let default =
        ManagerConfig::load(&MapEnvironment::test(), &MockSecretReader::default()).unwrap();
    assert_eq!(default.config.defaults.plane_critical_reserve, 3);
    for (value, valid) in [
        ("1", true),
        ("10", true),
        ("0", false),
        ("11", false),
        ("-1", false),
        ("3.5", false),
    ] {
        assert_eq!(
            ManagerConfig::load(
                &MapEnvironment::test().with("LINEX_PLANE_CRITICAL_RESERVE", value),
                &MockSecretReader::default()
            )
            .is_ok(),
            valid
        );
    }
}

#[test]
fn migration_command_loads_only_both_database_identities() {
    let environment = MapEnvironment::default()
        .with("LINEX_ENVIRONMENT", "production")
        .with(
            "LINEX_DATABASE_URL",
            "postgresql://runtime:synthetic-runtime@database.example.invalid/linex?sslmode=verify-full", // ggignore
        )
        .with(
            "LINEX_DATABASE_MIGRATION_URL",
            "postgresql://migration:synthetic-migration@database.example.invalid/linex?sslmode=verify-full", // ggignore
        );
    let config = MigrationConfig::load(&environment, &MockSecretReader::default()).unwrap();
    assert_eq!(config.environment, Environment::Production);
    let debug = format!("{config:?}");
    assert!(!debug.contains("synthetic-runtime"));
    assert!(!debug.contains("synthetic-migration"));

    for missing in ["LINEX_DATABASE_URL", "LINEX_DATABASE_MIGRATION_URL"] {
        let environment = environment.clone().without(missing);
        assert!(MigrationConfig::load(&environment, &MockSecretReader::default()).is_err());
    }
}

#[test]
fn production_service_rejects_migration_credentials_without_reading_the_file() {
    let inline = MapEnvironment::production().with(
        "LINEX_DATABASE_MIGRATION_URL",
        "postgresql://migration:synthetic@database.example.invalid/linex?sslmode=verify-full", // ggignore
    );
    assert_error(
        &inline,
        &production_reader(),
        "LINEX_DATABASE_MIGRATION_URL",
        ConfigErrorKind::InsecureProductionValue,
    );

    let file =
        MapEnvironment::production().with("LINEX_DATABASE_MIGRATION_URL_FILE", "/must/not/be/read");
    assert_error(
        &file,
        &production_reader(),
        "LINEX_DATABASE_MIGRATION_URL",
        ConfigErrorKind::InsecureProductionValue,
    );
}

#[test]
fn complete_production_configuration_enables_only_required_oauth() {
    let loaded = ManagerConfig::load(&MapEnvironment::production(), &production_reader()).unwrap();

    assert_eq!(loaded.config.runtime.environment, Environment::Production);
    assert!(loaded.config.database.runtime_url.is_some());
    assert!(loaded.config.encryption.is_some());
    assert!(loaded.config.s3.is_none());
    assert!(loaded.config.github_oauth.is_some());
    assert!(loaded.config.github_app.is_none());
    assert!(loaded.config.hetzner.is_none());
    assert!(loaded.warnings.is_empty());
}

#[test]
fn platform_admin_allowlist_is_numeric_bounded_unique_and_sorted() {
    let loaded = ManagerConfig::load(
        &MapEnvironment::production().with("LINEX_PLATFORM_ADMIN_GITHUB_IDS", "9002,9001"),
        &production_reader(),
    )
    .unwrap();
    assert_eq!(loaded.config.platform_admin_github_ids, [9001, 9002]);

    for value in ["", "0", "-1", "abc", "9001,9001", "9223372036854775808"] {
        assert_error(
            &MapEnvironment::production().with("LINEX_PLATFORM_ADMIN_GITHUB_IDS", value),
            &production_reader(),
            "LINEX_PLATFORM_ADMIN_GITHUB_IDS",
            ConfigErrorKind::InvalidValue,
        );
    }
    let too_many = (1..=33)
        .map(|value| value.to_string())
        .collect::<Vec<_>>()
        .join(",");
    assert_error(
        &MapEnvironment::production().with("LINEX_PLATFORM_ADMIN_GITHUB_IDS", &too_many),
        &production_reader(),
        "LINEX_PLATFORM_ADMIN_GITHUB_IDS",
        ConfigErrorKind::InvalidValue,
    );
}

#[test]
fn every_deferred_configuration_family_is_typed_as_one_complete_unit() {
    let environment = MapEnvironment::test()
        .with("LINEX_S3_ENDPOINT", "https://objects.example.invalid")
        .with("LINEX_S3_REGION", "test-region")
        .with("LINEX_S3_BUCKET", "test-bucket")
        .with("LINEX_S3_PATH_STYLE", "true")
        .with("LINEX_S3_ACCESS_KEY_ID", "synthetic-access-id")
        .with("LINEX_S3_SECRET_ACCESS_KEY_FILE", "/secrets/s3")
        .with("LINEX_GITHUB_OAUTH_CLIENT_ID", "synthetic-client-id")
        .with("LINEX_GITHUB_OAUTH_CLIENT_SECRET", "synthetic-oauth-secret")
        .with("LINEX_GITHUB_APP_ID", "42")
        .with("LINEX_GITHUB_APP_CLIENT_ID", "synthetic-app-client-id")
        .with(
            "LINEX_GITHUB_APP_CLIENT_SECRET",
            "synthetic-app-client-secret",
        )
        .with("LINEX_GITHUB_APP_PRIVATE_KEY_FILE", "/secrets/github-key")
        .with("LINEX_GITHUB_APP_WEBHOOK_SECRET_FILE", "/secrets/webhook")
        .with("LINEX_GITHUB_API_VERSION", "2026-03-10")
        .with("LINEX_HETZNER_API_TOKEN", "synthetic-hetzner-token")
        .with("LINEX_HETZNER_DEFAULT_LOCATION", "test-location")
        .with("LINEX_HETZNER_DEFAULT_IMAGE", "test-image")
        .with("LINEX_HETZNER_NETWORK_IDS", "11,12")
        .with("LINEX_HETZNER_FIREWALL_IDS", "21,22")
        .with("LINEX_ENCRYPTION_ACTIVE_KEY_VERSION", "v2")
        .with("LINEX_ENCRYPTION_ACTIVE_KEY_FILE", "/secrets/v2")
        .with("LINEX_ENCRYPTION_PREVIOUS_KEY_FILES", "v1=/secrets/v1")
        .with("LINEX_PLATFORM_ADMIN_GITHUB_IDS", "100,200")
        .with("LINEX_CODEX_CLI_VERSION", "1.2.3")
        .with(
            "LINEX_CODEX_CLI_UPDATE_SOURCE",
            "https://updates.example.invalid/codex",
        )
        .with("LINEX_WORKER_PROTOCOL_VERSION", "1")
        .with("LINEX_WORKER_IMAGE_VERSION", "worker-v1");
    let reader = MockSecretReader::default()
        .with("/secrets/s3", b"synthetic-s3-secret".to_vec())
        .with("/secrets/github-key", b"synthetic-private-key".to_vec())
        .with("/secrets/webhook", b"synthetic-webhook\n".to_vec())
        .with("/secrets/v2", b"synthetic-encryption-v2".to_vec())
        .with("/secrets/v1", b"synthetic-encryption-v1".to_vec());

    let loaded = ManagerConfig::load(&environment, &reader).unwrap();

    assert!(loaded.config.s3.is_some());
    assert!(loaded.config.github_oauth.is_some());
    assert!(loaded.config.github_app.is_some());
    assert!(loaded.config.hetzner.is_some());
    assert!(loaded.config.encryption.is_some());
    assert!(loaded.config.codex.is_some());
    assert!(loaded.config.worker.is_some());
    assert_eq!(loaded.config.platform_admin_github_ids, [100, 200]);
}

#[test]
fn app_only_configuration_requires_its_own_credentials_and_the_supported_rest_version() {
    let environment = MapEnvironment::test()
        .with("LINEX_GITHUB_APP_ID", "42")
        .with("LINEX_GITHUB_APP_CLIENT_ID", "Iv1.synthetic")
        .with(
            "LINEX_GITHUB_APP_CLIENT_SECRET",
            "synthetic-app-client-secret",
        )
        .with("LINEX_GITHUB_APP_PRIVATE_KEY_FILE", "/secrets/github-key")
        .with(
            "LINEX_GITHUB_APP_WEBHOOK_SECRET",
            "synthetic-app-webhook-secret",
        )
        .with("LINEX_GITHUB_API_VERSION", "2026-03-10");
    let reader =
        MockSecretReader::default().with("/secrets/github-key", b"synthetic-private-key".to_vec());
    let loaded = ManagerConfig::load(&environment, &reader).unwrap();
    assert!(loaded.config.github_oauth.is_none());
    let app = loaded.config.github_app.as_ref().unwrap();
    assert_eq!(app.client_id, "Iv1.synthetic");
    assert_eq!(app.api_version, "2026-03-10");
    let formatted = format!("{:?}", loaded.config);
    for value in [
        "synthetic-app-client-secret",
        "synthetic-app-webhook-secret",
        "synthetic-private-key",
    ] {
        assert!(!formatted.contains(value));
    }
    assert_error(
        &environment
            .clone()
            .with("LINEX_GITHUB_API_VERSION", "2022-11-28"),
        &reader,
        "LINEX_GITHUB_API_VERSION",
        ConfigErrorKind::InvalidValue,
    );
    assert!(
        ManagerConfig::load(
            &environment
                .clone()
                .without("LINEX_GITHUB_APP_CLIENT_SECRET"),
            &reader
        )
        .is_err()
    );
    assert_error(
        &environment.with("LINEX_GITHUB_APP_CLIENT_SECRET_FILE", "/secrets/client"),
        &reader,
        "LINEX_GITHUB_APP_CLIENT_SECRET",
        ConfigErrorKind::ConflictingSources,
    );
}

#[test]
fn production_rejects_non_https_public_and_ui_origins() {
    for setting in ["LINEX_PUBLIC_URL", "LINEX_UI_URL"] {
        let environment = MapEnvironment::production().with(setting, "http://example.invalid");
        assert_error(
            &environment,
            &production_reader(),
            setting,
            ConfigErrorKind::InsecureProductionValue,
        );
    }
}

#[test]
fn production_rejects_a_cross_host_ui_for_host_bound_same_site_cookies() {
    let environment = MapEnvironment::production().with("LINEX_UI_URL", "https://ui.other.invalid");
    assert_error(
        &environment,
        &production_reader(),
        "LINEX_UI_URL",
        ConfigErrorKind::InsecureProductionValue,
    );
}

#[test]
fn production_rejects_wildcard_proxy_networks_and_unknown_settings() {
    for value in [
        "0.0.0.0/0",
        "::/0",
        "0.0.0.0/1,128.0.0.0/1",
        "::/1,8000::/1",
    ] {
        let environment = MapEnvironment::production().with("LINEX_TRUSTED_PROXY_CIDRS", value);
        assert_error(
            &environment,
            &production_reader(),
            "LINEX_TRUSTED_PROXY_CIDRS",
            ConfigErrorKind::InvalidValue,
        );
    }

    let environment = MapEnvironment::production().with("LINEX_SESSION_SECURE", "true");
    assert_error(
        &environment,
        &production_reader(),
        "LINEX_SESSION_SECURE",
        ConfigErrorKind::UnknownSetting,
    );
}

#[test]
fn production_requires_verified_database_tls_for_every_database_role() {
    let migration_environment = MapEnvironment::default()
        .with("LINEX_ENVIRONMENT", "production")
        .with(
            "LINEX_DATABASE_URL",
            "postgresql://runtime@database.example.invalid/linex?sslmode=verify-full",
        )
        .with(
            "LINEX_DATABASE_MIGRATION_URL",
            "postgresql://migration@database.example.invalid/linex?sslmode=verify-full",
        );
    for setting in ["LINEX_DATABASE_URL", "LINEX_DATABASE_MIGRATION_URL"] {
        for url in [
            "postgresql://manager@database.example.invalid/linex",
            "postgresql://manager@database.example.invalid/linex?sslmode=disable",
            "postgresql://manager@database.example.invalid/linex?sslmode=allow",
            "postgresql://manager@database.example.invalid/linex?sslmode=prefer",
            "postgresql://manager@database.example.invalid/linex?sslmode=require",
            "postgresql://manager@database.example.invalid/linex?sslmode=verify-ca",
            "postgresql://manager@database.example.invalid/linex?sslmode=verify-full&sslmode=disable",
        ] {
            let environment = migration_environment.clone().with(setting, url);
            assert_migration_error(
                &environment,
                setting,
                ConfigErrorKind::InsecureProductionValue,
            );
        }
    }
}

#[test]
fn production_requires_database_and_encryption_material() {
    let missing_database = MapEnvironment::production().without("LINEX_DATABASE_URL");
    assert_error(
        &missing_database,
        &production_reader(),
        "LINEX_DATABASE_URL",
        ConfigErrorKind::Missing,
    );

    let missing_encryption = MapEnvironment::production()
        .without("LINEX_ENCRYPTION_ACTIVE_KEY_VERSION")
        .without("LINEX_ENCRYPTION_ACTIVE_KEY_FILE");
    assert_error(
        &missing_encryption,
        &production_reader(),
        "LINEX_ENCRYPTION_ACTIVE_KEY_VERSION",
        ConfigErrorKind::Missing,
    );
}

#[test]
fn session_cookies_are_host_only_in_every_environment() {
    let insecure = MapEnvironment::production().with("LINEX_SESSION_COOKIE_SECURE", "false");
    assert_error(
        &insecure,
        &production_reader(),
        "LINEX_SESSION_COOKIE_SECURE",
        ConfigErrorKind::InsecureProductionValue,
    );

    let host_prefix_with_domain = MapEnvironment::production()
        .with("LINEX_SESSION_COOKIE_NAME", "__Host-linex_session")
        .with("LINEX_SESSION_COOKIE_DOMAIN", "ui.example.invalid");
    assert_error(
        &host_prefix_with_domain,
        &production_reader(),
        "LINEX_SESSION_COOKIE_DOMAIN",
        ConfigErrorKind::InvalidValue,
    );

    let mismatched_domain =
        MapEnvironment::production().with("LINEX_SESSION_COOKIE_DOMAIN", "other.example.invalid");
    assert_error(
        &mismatched_domain,
        &production_reader(),
        "LINEX_SESSION_COOKIE_DOMAIN",
        ConfigErrorKind::InvalidValue,
    );

    let ui_only_domain =
        MapEnvironment::production().with("LINEX_SESSION_COOKIE_DOMAIN", "ui.example.invalid");
    assert_error(
        &ui_only_domain,
        &production_reader(),
        "LINEX_SESSION_COOKIE_DOMAIN",
        ConfigErrorKind::InvalidValue,
    );

    let shared_origin_with_domain = MapEnvironment::production()
        .with("LINEX_PUBLIC_URL", "https://app.example.invalid")
        .with("LINEX_UI_URL", "https://app.example.invalid")
        .with("LINEX_SESSION_COOKIE_DOMAIN", "app.example.invalid");
    assert_error(
        &shared_origin_with_domain,
        &production_reader(),
        "LINEX_SESSION_COOKIE_DOMAIN",
        ConfigErrorKind::InvalidValue,
    );

    let development_domain =
        MapEnvironment::test().with("LINEX_SESSION_COOKIE_DOMAIN", "127.0.0.1");
    assert_error(
        &development_domain,
        &MockSecretReader::default(),
        "LINEX_SESSION_COOKIE_DOMAIN",
        ConfigErrorKind::InvalidValue,
    );
}

#[test]
fn github_oauth_and_app_are_independent_and_fake_endpoints_are_non_production_only() {
    let oauth_only = MapEnvironment::test()
        .with("LINEX_GITHUB_OAUTH_CLIENT_ID", "synthetic-client")
        .with("LINEX_GITHUB_OAUTH_CLIENT_SECRET", "synthetic-secret")
        .with("LINEX_GITHUB_API_VERSION", "2026-03-10");
    let loaded = ManagerConfig::load(&oauth_only, &MockSecretReader::default()).unwrap();
    assert!(loaded.config.github_oauth.is_some());
    assert!(loaded.config.github_app.is_none());

    let fake = oauth_only
        .clone()
        .with("LINEX_GITHUB_OAUTH_MODE", "fake")
        .with(
            "LINEX_GITHUB_OAUTH_AUTHORIZE_URL",
            "http://127.0.0.1:18081/authorize",
        )
        .with(
            "LINEX_GITHUB_OAUTH_TOKEN_URL",
            "http://fake-github:8080/token",
        )
        .with("LINEX_GITHUB_OAUTH_API_URL", "http://fake-github:8080/");
    assert!(
        ManagerConfig::load(&fake, &MockSecretReader::default())
            .unwrap()
            .config
            .github_oauth
            .is_some()
    );

    let production_fake = MapEnvironment::production()
        .with("LINEX_GITHUB_OAUTH_MODE", "fake")
        .with(
            "LINEX_GITHUB_OAUTH_AUTHORIZE_URL",
            "https://fake.example.invalid/authorize",
        )
        .with(
            "LINEX_GITHUB_OAUTH_TOKEN_URL",
            "https://fake.example.invalid/token",
        )
        .with(
            "LINEX_GITHUB_OAUTH_API_URL",
            "https://fake.example.invalid/",
        );
    assert_error(
        &production_fake,
        &production_reader(),
        "LINEX_GITHUB_OAUTH_MODE",
        ConfigErrorKind::InsecureProductionValue,
    );
}

#[test]
fn production_rejects_walking_skeleton_provider_switches() {
    for key in [
        "LINEX_PLANE_MODE",
        "LINEX_GITHUB_APP_MODE",
        "LINEX_HETZNER_MODE",
        "LINEX_CODEX_MODE",
        "LINEX_S3_MODE",
    ] {
        assert_error(
            &MapEnvironment::production().with(key, "fake"),
            &production_reader(),
            key,
            ConfigErrorKind::UnknownSetting,
        );
    }
}

#[test]
fn secret_sources_fail_closed_and_file_failures_are_value_free() {
    let conflicting = MapEnvironment::test()
        .with("LINEX_DATABASE_URL", "postgresql://db.invalid/linex")
        .with("LINEX_DATABASE_URL_FILE", "/secret/canary-path");
    assert_error(
        &conflicting,
        &MockSecretReader::default(),
        "LINEX_DATABASE_URL",
        ConfigErrorKind::ConflictingSources,
    );

    let from_file = MapEnvironment::test().with("LINEX_DATABASE_URL_FILE", "/secret/database");
    assert_error(
        &from_file,
        &MockSecretReader::default().unreadable("/secret/database"),
        "LINEX_DATABASE_URL_FILE",
        ConfigErrorKind::UnreadableFile,
    );
    assert_error(
        &from_file,
        &MockSecretReader::default().oversized("/secret/database"),
        "LINEX_DATABASE_URL_FILE",
        ConfigErrorKind::OversizedFile,
    );
    assert_error(
        &from_file,
        &MockSecretReader::default().with("/secret/database", Vec::new()),
        "LINEX_DATABASE_URL_FILE",
        ConfigErrorKind::EmptySecret,
    );
}

#[cfg(unix)]
#[test]
fn filesystem_secret_reader_rejects_a_fifo_without_blocking_on_open() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory = std::env::temp_dir().join(format!(
        "linex-secret-reader-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir(&directory).unwrap();
    let fifo = directory.join("secret.fifo");
    let status = Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(status.success());

    let result = FileSecretReader.read_bounded(&fifo, 32);

    fs::remove_file(&fifo).unwrap();
    fs::remove_dir(&directory).unwrap();
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn previous_encryption_keys_have_count_and_aggregate_byte_bounds() {
    let too_many = (0..33)
        .map(|index| format!("v{index}=/secrets/v{index}"))
        .collect::<Vec<_>>()
        .join(",");
    let count_environment = MapEnvironment::test()
        .with("LINEX_ENCRYPTION_ACTIVE_KEY_VERSION", "active")
        .with("LINEX_ENCRYPTION_ACTIVE_KEY_FILE", "/secrets/active")
        .with("LINEX_ENCRYPTION_PREVIOUS_KEY_FILES", &too_many);
    assert_error(
        &count_environment,
        &MockSecretReader::default().with("/secrets/active", b"active".to_vec()),
        "LINEX_ENCRYPTION_PREVIOUS_KEY_FILES",
        ConfigErrorKind::InvalidValue,
    );

    let aggregate_environment = MapEnvironment::test()
        .with("LINEX_ENCRYPTION_ACTIVE_KEY_VERSION", "active")
        .with("LINEX_ENCRYPTION_ACTIVE_KEY_FILE", "/secrets/active")
        .with(
            "LINEX_ENCRYPTION_PREVIOUS_KEY_FILES",
            "v1=/secrets/v1,v2=/secrets/v2",
        );
    let aggregate_reader = MockSecretReader::default()
        .with("/secrets/active", b"active".to_vec())
        .with("/secrets/v1", vec![b'a'; 40 * 1024])
        .with("/secrets/v2", vec![b'b'; 40 * 1024]);
    assert_error(
        &aggregate_environment,
        &aggregate_reader,
        "LINEX_ENCRYPTION_PREVIOUS_KEY_FILES",
        ConfigErrorKind::InvalidValue,
    );
}

#[test]
fn secret_canaries_never_appear_in_debug_or_configuration_errors() {
    const INLINE_CANARY: &str = "LINEX_TEST_SECRET_CANARY_ALPHA_7419";
    const FILE_CANARY: &str = "LINEX_TEST_SECRET_CANARY_BETA_8520";
    let environment = MapEnvironment::test()
        .with(
            "LINEX_DATABASE_URL",
            &format!("postgresql://manager:{INLINE_CANARY}@db.invalid/linex"),
        )
        .with("LINEX_ENCRYPTION_ACTIVE_KEY_VERSION", "v1")
        .with("LINEX_ENCRYPTION_ACTIVE_KEY_FILE", "/secret/encryption")
        .with("LINEX_PLATFORM_ADMIN_GITHUB_IDS", "74198520");
    let reader = MockSecretReader::default().with("/secret/encryption", FILE_CANARY.as_bytes());

    let loaded = ManagerConfig::load(&environment, &reader).unwrap();
    let rendered = format!("{loaded:?}");
    assert!(!rendered.contains(INLINE_CANARY));
    assert!(!rendered.contains(FILE_CANARY));
    assert!(!rendered.contains("74198520"));
    assert!(rendered.contains("<redacted>"));

    let conflict = environment.with("LINEX_DATABASE_URL_FILE", "/secret/path-canary");
    let error = ManagerConfig::load(&conflict, &reader).unwrap_err();
    let rendered_error = format!("{error:?} {error}");
    assert!(!rendered_error.contains(INLINE_CANARY));
    assert!(!rendered_error.contains(FILE_CANARY));
    assert!(!rendered_error.contains("path-canary"));
}

#[test]
fn startup_error_output_contains_no_secret_value_or_file_path() {
    const SECRET_CANARY: &str = "LINEX_STARTUP_SECRET_CANARY_9631";
    const PATH_CANARY: &str = "/secret/LINEX_STARTUP_PATH_CANARY_0742";
    let output = Command::new(env!("CARGO_BIN_EXE_linex-manager"))
        .arg("serve")
        .env_clear()
        .env("LINEX_ENVIRONMENT", "production")
        .env("LINEX_PUBLIC_URL", "https://manager.example.invalid")
        .env("LINEX_UI_URL", "https://manager.example.invalid")
        .env(
            "LINEX_DATABASE_URL",
            format!("postgresql://manager:{SECRET_CANARY}@db.invalid/linex"),
        )
        .env("LINEX_DATABASE_URL_FILE", PATH_CANARY)
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();

    assert!(!output.status.success());
    assert!(stderr.contains("LINEX_DATABASE_URL"));
    assert!(stderr.contains("conflicting_sources"));
    assert!(!stderr.contains(SECRET_CANARY));
    assert!(!stderr.contains(PATH_CANARY));
}

#[test]
fn malformed_typed_values_are_rejected_table_driven() {
    let cases = [
        ("LINEX_ENVIRONMENT", "staging", "LINEX_ENVIRONMENT"),
        ("LINEX_BIND_ADDR", "localhost", "LINEX_BIND_ADDR"),
        (
            "LINEX_TRUSTED_PROXY_CIDRS",
            "not-a-cidr",
            "LINEX_TRUSTED_PROXY_CIDRS",
        ),
        (
            "LINEX_PUBLIC_URL",
            "http://user@example.invalid",
            "LINEX_PUBLIC_URL",
        ),
        (
            "LINEX_UI_URL",
            "http://example.invalid/path",
            "LINEX_UI_URL",
        ),
        (
            "LINEX_PUBLIC_URL",
            "http://example.invalid?secret=query",
            "LINEX_PUBLIC_URL",
        ),
        (
            "LINEX_UI_URL",
            "http://example.invalid/#fragment",
            "LINEX_UI_URL",
        ),
        (
            "LINEX_DATABASE_URL",
            "https://database.example.invalid/linex",
            "LINEX_DATABASE_URL",
        ),
        (
            "LINEX_PLATFORM_ADMIN_GITHUB_IDS",
            "1,not-an-id",
            "LINEX_PLATFORM_ADMIN_GITHUB_IDS",
        ),
        (
            "LINEX_SESSION_INACTIVITY_TIMEOUT_SECONDS",
            "forever",
            "LINEX_SESSION_INACTIVITY_TIMEOUT_SECONDS",
        ),
        (
            "LINEX_SESSION_ABSOLUTE_LIFETIME_SECONDS",
            "10",
            "LINEX_SESSION_ABSOLUTE_LIFETIME_SECONDS",
        ),
        (
            "LINEX_SESSION_COOKIE_SECURE",
            "sometimes",
            "LINEX_SESSION_COOKIE_SECURE",
        ),
        ("LINEX_LOG_FILTER", "debug", "LINEX_LOG_FILTER"),
        (
            "LINEX_DEFAULT_PROJECT_CONCURRENCY",
            "6",
            "LINEX_DEFAULT_PROJECT_CONCURRENCY",
        ),
    ];
    for (name, value, expected_setting) in cases {
        let environment = MapEnvironment::test().with(name, value);
        assert_error(
            &environment,
            &MockSecretReader::default(),
            expected_setting,
            ConfigErrorKind::InvalidValue,
        );
    }
}

#[test]
fn incomplete_deferred_families_do_not_partially_enable() {
    for (name, value) in [
        ("LINEX_S3_ENDPOINT", "https://objects.example.invalid"),
        ("LINEX_S3_PATH_STYLE", "true"),
        ("LINEX_GITHUB_APP_ID", "42"),
        ("LINEX_HETZNER_API_TOKEN", "synthetic-token"),
        ("LINEX_CODEX_CLI_VERSION", "1.2.3"),
        ("LINEX_WORKER_PROTOCOL_VERSION", "1"),
        ("LINEX_ENCRYPTION_PREVIOUS_KEY_FILES", "v1=/secret/previous"),
    ] {
        let error = ManagerConfig::load(
            &MapEnvironment::test().with(name, value),
            &MockSecretReader::default(),
        )
        .expect_err("partial family must fail");
        assert!(matches!(
            error.kind(),
            ConfigErrorKind::Missing | ConfigErrorKind::IncompleteFamily
        ));
    }
}

#[test]
fn project_script_bounds_are_trusted_config_and_contain_stage_defaults() {
    let load = |minimum: &str, maximum: &str| {
        ManagerConfig::load(
            &MapEnvironment::test()
                .with("LINEX_SCRIPT_TIMEOUT_MIN_SECONDS", minimum)
                .with("LINEX_SCRIPT_TIMEOUT_MAX_SECONDS", maximum),
            &MockSecretReader::default(),
        )
    };
    let defaults = ManagerConfig::load(&MapEnvironment::test(), &MockSecretReader::default())
        .unwrap()
        .config
        .defaults;
    assert_eq!(
        (
            defaults.script_timeout_min_seconds,
            defaults.script_timeout_max_seconds
        ),
        (1, 7200)
    );
    for (minimum, maximum) in [("1", "1800"), ("300", "7200"), ("60", "3600")] {
        let config = load(minimum, maximum).unwrap().config;
        let inputs = linex_domain::SettingsDefaults::v1(
            config.defaults.script_timeout_min_seconds,
            config.defaults.script_timeout_max_seconds,
        );
        assert!(
            linex_domain::ProjectSettings::default()
                .normalize_and_resolve(&inputs)
                .is_ok()
        );
    }
    for (minimum, maximum, setting) in [
        ("0", "7200", "LINEX_SCRIPT_TIMEOUT_MIN_SECONDS"),
        ("301", "7200", "LINEX_SCRIPT_TIMEOUT_MIN_SECONDS"),
        ("1", "1799", "LINEX_SCRIPT_TIMEOUT_MAX_SECONDS"),
        ("1", "0", "LINEX_SCRIPT_TIMEOUT_MAX_SECONDS"),
        ("x", "7200", "LINEX_SCRIPT_TIMEOUT_MIN_SECONDS"),
    ] {
        let error = load(minimum, maximum).unwrap_err();
        assert_eq!(error.setting(), setting);
        assert_eq!(error.kind(), ConfigErrorKind::InvalidValue);
    }
}
