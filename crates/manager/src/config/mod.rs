//! Typed `LINEX_` deployment configuration.

mod secret;

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    fmt,
    net::SocketAddr,
    path::{Path, PathBuf},
    str::FromStr,
    time::Duration,
};

use ipnet::IpNet;
use url::Url;

use secret::MAX_SECRET_FILE_BYTES;
pub use secret::{FileSecretReader, SecretBytes, SecretReader, SecretText};

const PUBLIC_URL: &str = "LINEX_PUBLIC_URL";
const UI_URL: &str = "LINEX_UI_URL";
const DATABASE_URL: &str = "LINEX_DATABASE_URL";
const DATABASE_URL_FILE: &str = "LINEX_DATABASE_URL_FILE";
const DATABASE_MIGRATION_URL: &str = "LINEX_DATABASE_MIGRATION_URL";
const DATABASE_MIGRATION_URL_FILE: &str = "LINEX_DATABASE_MIGRATION_URL_FILE";
const ENCRYPTION_ACTIVE_KEY_FILE: &str = "LINEX_ENCRYPTION_ACTIVE_KEY_FILE";
const MAX_PREVIOUS_ENCRYPTION_KEYS: usize = 32;
const MAX_PREVIOUS_ENCRYPTION_KEY_BYTES: usize = MAX_SECRET_FILE_BYTES;

/// Every environment variable recognized through M1.4.
pub const SETTING_NAMES: &[&str] = &[
    "LINEX_ENVIRONMENT",
    PUBLIC_URL,
    UI_URL,
    "LINEX_BIND_ADDR",
    "LINEX_TRUSTED_PROXY_CIDRS",
    "LINEX_LOG_FILTER",
    DATABASE_URL,
    DATABASE_URL_FILE,
    DATABASE_MIGRATION_URL,
    DATABASE_MIGRATION_URL_FILE,
    "LINEX_DATABASE_MAX_CONNECTIONS",
    "LINEX_PLANE_CRITICAL_RESERVE",
    "LINEX_S3_ENDPOINT",
    "LINEX_S3_REGION",
    "LINEX_S3_BUCKET",
    "LINEX_S3_PATH_STYLE",
    "LINEX_S3_ACCESS_KEY_ID",
    "LINEX_S3_ACCESS_KEY_ID_FILE",
    "LINEX_S3_SECRET_ACCESS_KEY",
    "LINEX_S3_SECRET_ACCESS_KEY_FILE",
    "LINEX_GITHUB_OAUTH_CLIENT_ID",
    "LINEX_GITHUB_OAUTH_CLIENT_SECRET",
    "LINEX_GITHUB_OAUTH_CLIENT_SECRET_FILE",
    "LINEX_GITHUB_OAUTH_MODE",
    "LINEX_GITHUB_OAUTH_AUTHORIZE_URL",
    "LINEX_GITHUB_OAUTH_TOKEN_URL",
    "LINEX_GITHUB_OAUTH_API_URL",
    "LINEX_GITHUB_APP_ID",
    "LINEX_GITHUB_APP_CLIENT_ID",
    "LINEX_GITHUB_APP_CLIENT_SECRET",
    "LINEX_GITHUB_APP_CLIENT_SECRET_FILE",
    "LINEX_GITHUB_APP_PRIVATE_KEY_FILE",
    "LINEX_GITHUB_APP_WEBHOOK_SECRET",
    "LINEX_GITHUB_APP_WEBHOOK_SECRET_FILE",
    "LINEX_GITHUB_API_VERSION",
    "LINEX_HETZNER_API_TOKEN",
    "LINEX_HETZNER_API_TOKEN_FILE",
    "LINEX_HETZNER_DEFAULT_LOCATION",
    "LINEX_HETZNER_DEFAULT_IMAGE",
    "LINEX_HETZNER_NETWORK_IDS",
    "LINEX_HETZNER_FIREWALL_IDS",
    "LINEX_ENCRYPTION_ACTIVE_KEY_VERSION",
    ENCRYPTION_ACTIVE_KEY_FILE,
    "LINEX_ENCRYPTION_PREVIOUS_KEY_FILES",
    "LINEX_PLATFORM_ADMIN_GITHUB_IDS",
    "LINEX_CODEX_CLI_VERSION",
    "LINEX_CODEX_CLI_UPDATE_SOURCE",
    "LINEX_CODEX_CLI_PATH",
    "LINEX_CODEX_AUTH_DIRECTORY",
    "LINEX_WORKER_PROTOCOL_VERSION",
    "LINEX_WORKER_IMAGE_VERSION",
    "LINEX_SESSION_COOKIE_NAME",
    "LINEX_SESSION_COOKIE_DOMAIN",
    "LINEX_SESSION_COOKIE_SECURE",
    "LINEX_SESSION_INACTIVITY_TIMEOUT_SECONDS",
    "LINEX_SESSION_ABSOLUTE_LIFETIME_SECONDS",
    "LINEX_DEFAULT_ARTIFACT_RETENTION_DAYS",
    "LINEX_SCHEDULER_GLOBAL_CONCURRENCY",
    "LINEX_DEFAULT_PROJECT_CONCURRENCY",
    "LINEX_SCRIPT_TIMEOUT_MIN_SECONDS",
    "LINEX_SCRIPT_TIMEOUT_MAX_SECONDS",
];

/// Deployment environment with deliberately closed accepted values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Environment {
    Development,
    Test,
    Production,
}

impl Environment {
    #[must_use]
    pub const fn is_production(self) -> bool {
        matches!(self, Self::Production)
    }
}

/// Stable, value-free configuration failure categories.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConfigErrorKind {
    Missing,
    UnknownSetting,
    ConflictingSources,
    InvalidValue,
    InvalidEncoding,
    UnreadableFile,
    OversizedFile,
    EmptySecret,
    IncompleteFamily,
    InsecureProductionValue,
}

impl ConfigErrorKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::UnknownSetting => "unknown_setting",
            Self::ConflictingSources => "conflicting_sources",
            Self::InvalidValue => "invalid_value",
            Self::InvalidEncoding => "invalid_encoding",
            Self::UnreadableFile => "unreadable_file",
            Self::OversizedFile => "oversized_file",
            Self::EmptySecret => "empty_secret",
            Self::IncompleteFamily => "incomplete_family",
            Self::InsecureProductionValue => "insecure_production_value",
        }
    }
}

/// A safe configuration failure containing no supplied value, path, or I/O source.
#[derive(Clone, Eq, PartialEq)]
pub struct ConfigError {
    setting: String,
    kind: ConfigErrorKind,
}

impl ConfigError {
    fn new(setting: impl Into<String>, kind: ConfigErrorKind) -> Self {
        Self {
            setting: setting.into(),
            kind,
        }
    }

    #[must_use]
    pub fn setting(&self) -> &str {
        &self.setting
    }

    #[must_use]
    pub const fn kind(&self) -> ConfigErrorKind {
        self.kind
    }
}

impl fmt::Debug for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ConfigError")
            .field("setting", &self.setting)
            .field("kind", &self.kind.as_str())
            .finish()
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "invalid configuration for {}: {}",
            self.setting,
            self.kind.as_str()
        )
    }
}

impl std::error::Error for ConfigError {}

/// Name-only warning for a development/test setting that is not recognized.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfigWarning {
    setting: String,
}

impl ConfigWarning {
    #[must_use]
    pub fn setting(&self) -> &str {
        &self.setting
    }
}

/// Source of configuration entries, injectable for deterministic tests.
pub trait EnvironmentSource {
    fn entries(&self) -> Vec<(OsString, OsString)>;
}

/// Production process-environment source.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProcessEnvironment;

impl EnvironmentSource for ProcessEnvironment {
    fn entries(&self) -> Vec<(OsString, OsString)> {
        std::env::vars_os().collect()
    }
}

/// Runtime server configuration.
#[derive(Debug)]
pub struct RuntimeConfig {
    pub environment: Environment,
    pub public_url: Url,
    pub ui_url: Url,
    pub bind_addr: SocketAddr,
    pub trusted_proxy_cidrs: Vec<IpNet>,
    pub log_filter: String,
}

/// Database settings. M1.4 consumes these and supplies the readiness probe.
#[derive(Debug)]
pub struct DatabaseConfig {
    pub runtime_url: Option<SecretText>,
    pub max_connections: u32,
}

/// Narrow configuration for the explicit offline migration command.
#[derive(Debug)]
pub struct MigrationConfig {
    pub environment: Environment,
    pub runtime_url: SecretText,
    pub migration_url: SecretText,
}

/// Private S3-compatible object storage settings.
#[derive(Debug)]
pub struct S3Config {
    pub endpoint: Url,
    pub region: String,
    pub bucket: String,
    pub path_style: bool,
    pub access_key_id: SecretText,
    pub secret_access_key: SecretText,
}

/// Closed provider selection for human GitHub OAuth.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GitHubOAuthMode {
    GitHub,
    Fake,
}

/// Human identity OAuth settings, separate from repository integration.
#[derive(Debug)]
pub struct GitHubOAuthConfig {
    pub client_id: String,
    pub client_secret: SecretText,
    pub api_version: String,
    pub mode: GitHubOAuthMode,
    pub authorize_url: Option<Url>,
    pub token_url: Option<Url>,
    pub api_url: Option<Url>,
}

/// GitHub App credentials are independent of human OAuth identity credentials.
#[derive(Debug)]
pub struct GitHubAppConfig {
    pub app_id: u64,
    pub client_id: String,
    pub client_secret: SecretText,
    pub app_private_key: SecretBytes,
    pub app_webhook_secret: SecretText,
    pub api_version: String,
}

/// Deferred Hetzner adapter settings.
#[derive(Debug)]
pub struct HetznerConfig {
    pub api_token: SecretText,
    pub default_location: String,
    pub default_image: String,
    pub network_ids: Vec<u64>,
    pub firewall_ids: Vec<u64>,
}

/// Deployment encryption key references for recoverable credentials.
#[derive(Debug)]
pub struct EncryptionConfig {
    pub active_version: String,
    pub active_key: SecretBytes,
    pub previous_keys: BTreeMap<String, SecretBytes>,
}

/// Pinned Codex configuration and optional Manager-side auth runtime.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CodexConfig {
    pub cli_version: String,
    pub update_source: Url,
    pub auth_executable: Option<PathBuf>,
    pub auth_directory: Option<PathBuf>,
}

/// Deferred worker compatibility settings.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkerConfig {
    pub protocol_version: u32,
    pub image_version: String,
}

/// Normative session defaults consumed by M2.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionConfig {
    pub cookie_name: String,
    pub cookie_secure: bool,
    pub inactivity_timeout: Duration,
    pub absolute_lifetime: Duration,
}

/// Bounded defaults consumed by later persisted settings/schedulers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlatformDefaults {
    pub script_timeout_min_seconds: u32,
    pub script_timeout_max_seconds: u32,
    pub plane_critical_reserve: u32,
    pub artifact_retention_days: u16,
    pub global_concurrency: u16,
    pub project_concurrency: u8,
}

/// Complete M1.3 configuration model, including typed deferred families.
pub struct ManagerConfig {
    pub runtime: RuntimeConfig,
    pub database: DatabaseConfig,
    pub s3: Option<S3Config>,
    pub github_oauth: Option<GitHubOAuthConfig>,
    pub github_app: Option<GitHubAppConfig>,
    pub hetzner: Option<HetznerConfig>,
    pub encryption: Option<EncryptionConfig>,
    pub platform_admin_github_ids: Vec<i64>,
    pub codex: Option<CodexConfig>,
    pub worker: Option<WorkerConfig>,
    pub session: SessionConfig,
    pub defaults: PlatformDefaults,
}

impl fmt::Debug for ManagerConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ManagerConfig")
            .field("runtime", &self.runtime)
            .field("database", &self.database)
            .field("s3", &self.s3)
            .field("github_oauth", &self.github_oauth)
            .field("github_app", &self.github_app)
            .field("hetzner", &self.hetzner)
            .field("encryption", &self.encryption)
            .field("platform_admin_github_ids", &"<redacted>")
            .field("codex", &self.codex)
            .field("worker", &self.worker)
            .field("session", &self.session)
            .field("defaults", &self.defaults)
            .finish()
    }
}

/// Successful configuration load plus deferred development/test warnings.
#[derive(Debug)]
pub struct LoadedConfig {
    pub config: ManagerConfig,
    pub warnings: Vec<ConfigWarning>,
}

impl ManagerConfig {
    /// Load from the process environment and real filesystem.
    ///
    /// # Errors
    ///
    /// Returns a safe setting name and category when configuration is absent,
    /// malformed, insecure, or cannot be read.
    pub fn from_process_environment() -> Result<LoadedConfig, ConfigError> {
        Self::load(&ProcessEnvironment, &FileSecretReader)
    }

    /// Load through injected environment and secret-reader boundaries.
    ///
    /// # Errors
    ///
    /// Returns a safe setting name and category when configuration is absent,
    /// malformed, insecure, or cannot be read.
    pub fn load(
        environment_source: &impl EnvironmentSource,
        secret_reader: &impl SecretReader,
    ) -> Result<LoadedConfig, ConfigError> {
        let ParsedEnvironment {
            values,
            environment,
            warnings,
        } = load_environment(environment_source)?;
        let runtime = load_runtime(&values, environment)?;
        let database = load_database(&values, secret_reader, environment)?;

        let s3 = load_s3(&values, secret_reader, environment)?;
        let (github_oauth, github_app) = load_github(&values, secret_reader, environment)?;
        let hetzner = load_hetzner(&values, secret_reader)?;
        let encryption = load_encryption(&values, secret_reader, environment)?;
        let platform_admin_github_ids = parse_platform_admin_ids(
            optional(&values, "LINEX_PLATFORM_ADMIN_GITHUB_IDS").unwrap_or_default(),
            "LINEX_PLATFORM_ADMIN_GITHUB_IDS",
            !environment.is_production(),
        )?;
        let codex = load_codex(&values, environment)?;
        let worker = load_worker(&values)?;
        let session = load_session(&values, environment)?;
        let defaults = PlatformDefaults {
            script_timeout_min_seconds: parse_bounded(
                optional(&values, "LINEX_SCRIPT_TIMEOUT_MIN_SECONDS").unwrap_or("1"),
                "LINEX_SCRIPT_TIMEOUT_MIN_SECONDS",
                1,
                300,
            )?,
            script_timeout_max_seconds: parse_bounded(
                optional(&values, "LINEX_SCRIPT_TIMEOUT_MAX_SECONDS").unwrap_or("7200"),
                "LINEX_SCRIPT_TIMEOUT_MAX_SECONDS",
                1_800,
                u32::MAX,
            )?,
            plane_critical_reserve: parse_bounded(
                optional(&values, "LINEX_PLANE_CRITICAL_RESERVE").unwrap_or("3"),
                "LINEX_PLANE_CRITICAL_RESERVE",
                1,
                10,
            )?,
            artifact_retention_days: parse_bounded(
                optional(&values, "LINEX_DEFAULT_ARTIFACT_RETENTION_DAYS").unwrap_or("30"),
                "LINEX_DEFAULT_ARTIFACT_RETENTION_DAYS",
                1,
                90,
            )?,
            global_concurrency: parse_bounded(
                optional(&values, "LINEX_SCHEDULER_GLOBAL_CONCURRENCY").unwrap_or("10"),
                "LINEX_SCHEDULER_GLOBAL_CONCURRENCY",
                1,
                u16::MAX,
            )?,
            project_concurrency: parse_bounded(
                optional(&values, "LINEX_DEFAULT_PROJECT_CONCURRENCY").unwrap_or("1"),
                "LINEX_DEFAULT_PROJECT_CONCURRENCY",
                1,
                5,
            )?,
        };

        Ok(LoadedConfig {
            config: Self {
                runtime,
                database,
                s3,
                github_oauth,
                github_app,
                hetzner,
                encryption,
                platform_admin_github_ids,
                codex,
                worker,
                session,
                defaults,
            },
            warnings,
        })
    }
}

impl MigrationConfig {
    /// Load only the environment identity and two database credentials needed
    /// by the explicit migration command.
    ///
    /// # Errors
    ///
    /// Returns a safe configuration category when either identity is absent,
    /// malformed, conflicting, unreadable, or insecure for production.
    pub fn from_process_environment() -> Result<Self, ConfigError> {
        Self::load(&ProcessEnvironment, &FileSecretReader)
    }

    /// Load the explicit migration inputs through injectable test boundaries.
    ///
    /// # Errors
    ///
    /// Returns a safe configuration category when either identity is absent,
    /// malformed, conflicting, unreadable, or insecure for production.
    pub fn load(
        environment_source: &impl EnvironmentSource,
        secret_reader: &impl SecretReader,
    ) -> Result<Self, ConfigError> {
        let ParsedEnvironment {
            values,
            environment,
            warnings: _,
        } = load_environment(environment_source)?;
        let runtime_url =
            secret_text_pair(&values, DATABASE_URL, DATABASE_URL_FILE, secret_reader)?
                .ok_or_else(|| ConfigError::new(DATABASE_URL, ConfigErrorKind::Missing))?;
        let migration_url = secret_text_pair(
            &values,
            DATABASE_MIGRATION_URL,
            DATABASE_MIGRATION_URL_FILE,
            secret_reader,
        )?
        .ok_or_else(|| ConfigError::new(DATABASE_MIGRATION_URL, ConfigErrorKind::Missing))?;
        validate_database_url(&runtime_url, DATABASE_URL, environment)?;
        validate_database_url(&migration_url, DATABASE_MIGRATION_URL, environment)?;
        Ok(Self {
            environment,
            runtime_url,
            migration_url,
        })
    }
}

struct ParsedEnvironment {
    values: BTreeMap<String, String>,
    environment: Environment,
    warnings: Vec<ConfigWarning>,
}

fn load_environment(source: &impl EnvironmentSource) -> Result<ParsedEnvironment, ConfigError> {
    let mut values = BTreeMap::new();
    let mut invalid_linex_name = false;
    for (name, value) in source.entries() {
        let Some(name) = name.to_str() else {
            if os_starts_with_linex(&name) {
                invalid_linex_name = true;
            }
            continue;
        };
        if !name.starts_with("LINEX_") {
            continue;
        }
        let value = value.to_str().ok_or_else(|| {
            ConfigError::new(safe_setting_name(name), ConfigErrorKind::InvalidEncoding)
        })?;
        values.insert(name.to_owned(), value.to_owned());
    }
    if invalid_linex_name {
        return Err(ConfigError::new(
            "<invalid LINEX setting>",
            ConfigErrorKind::InvalidEncoding,
        ));
    }

    let environment = match required(&values, "LINEX_ENVIRONMENT")? {
        "development" => Environment::Development,
        "test" => Environment::Test,
        "production" => Environment::Production,
        _ => {
            return Err(ConfigError::new(
                "LINEX_ENVIRONMENT",
                ConfigErrorKind::InvalidValue,
            ));
        }
    };
    let known = SETTING_NAMES.iter().copied().collect::<BTreeSet<_>>();
    let unknown = values
        .keys()
        .filter(|name| !known.contains(name.as_str()))
        .map(|name| safe_setting_name(name))
        .collect::<Vec<_>>();
    if environment.is_production()
        && let Some(setting) = unknown.first()
    {
        return Err(ConfigError::new(
            setting.clone(),
            ConfigErrorKind::UnknownSetting,
        ));
    }
    let warnings = unknown
        .into_iter()
        .map(|setting| ConfigWarning { setting })
        .collect();
    Ok(ParsedEnvironment {
        values,
        environment,
        warnings,
    })
}

fn load_runtime(
    values: &BTreeMap<String, String>,
    environment: Environment,
) -> Result<RuntimeConfig, ConfigError> {
    let public_url = origin_url(
        optional(values, PUBLIC_URL)
            .or_else(|| (!environment.is_production()).then_some("http://127.0.0.1:8080"))
            .ok_or_else(|| ConfigError::new(PUBLIC_URL, ConfigErrorKind::Missing))?,
        PUBLIC_URL,
        environment,
    )?;
    let ui_url = origin_url(
        optional(values, UI_URL)
            .or_else(|| (!environment.is_production()).then_some("http://127.0.0.1:5173"))
            .ok_or_else(|| ConfigError::new(UI_URL, ConfigErrorKind::Missing))?,
        UI_URL,
        environment,
    )?;
    if environment.is_production() && public_url.host_str() != ui_url.host_str() {
        return Err(ConfigError::new(
            UI_URL,
            ConfigErrorKind::InsecureProductionValue,
        ));
    }
    let bind_addr = parse_value(
        optional(values, "LINEX_BIND_ADDR").unwrap_or("127.0.0.1:8080"),
        "LINEX_BIND_ADDR",
    )?;
    let trusted_proxy_cidrs =
        parse_cidrs(optional(values, "LINEX_TRUSTED_PROXY_CIDRS").unwrap_or_default())?;
    let log_filter = optional(values, "LINEX_LOG_FILTER")
        .unwrap_or("linex_manager=info")
        .to_owned();
    validate_log_filter(&log_filter)?;
    Ok(RuntimeConfig {
        environment,
        public_url,
        ui_url,
        bind_addr,
        trusted_proxy_cidrs,
        log_filter,
    })
}

fn load_database(
    values: &BTreeMap<String, String>,
    reader: &impl SecretReader,
    environment: Environment,
) -> Result<DatabaseConfig, ConfigError> {
    if environment.is_production()
        && (optional(values, DATABASE_MIGRATION_URL).is_some()
            || optional(values, DATABASE_MIGRATION_URL_FILE).is_some())
    {
        return Err(ConfigError::new(
            DATABASE_MIGRATION_URL,
            ConfigErrorKind::InsecureProductionValue,
        ));
    }
    let runtime_url = secret_text_pair(values, DATABASE_URL, DATABASE_URL_FILE, reader)?;
    if environment.is_production() && runtime_url.is_none() {
        return Err(ConfigError::new(DATABASE_URL, ConfigErrorKind::Missing));
    }
    if let Some(value) = &runtime_url {
        validate_database_url(value, DATABASE_URL, environment)?;
    }
    let max_connections = parse_bounded(
        optional(values, "LINEX_DATABASE_MAX_CONNECTIONS").unwrap_or("10"),
        "LINEX_DATABASE_MAX_CONNECTIONS",
        1_u32,
        100_u32,
    )?;
    Ok(DatabaseConfig {
        runtime_url,
        max_connections,
    })
}

fn os_starts_with_linex(name: &OsStr) -> bool {
    name.to_string_lossy().starts_with("LINEX_")
}

fn safe_setting_name(name: &str) -> String {
    if name.len() <= 128
        && name.starts_with("LINEX_")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
    {
        name.to_owned()
    } else {
        "<invalid LINEX setting>".to_owned()
    }
}

fn optional<'a>(values: &'a BTreeMap<String, String>, setting: &str) -> Option<&'a str> {
    values
        .get(setting)
        .map(String::as_str)
        .filter(|value| !value.is_empty())
}

fn required<'a>(
    values: &'a BTreeMap<String, String>,
    setting: &str,
) -> Result<&'a str, ConfigError> {
    optional(values, setting).ok_or_else(|| ConfigError::new(setting, ConfigErrorKind::Missing))
}

fn parse_value<T: FromStr>(value: &str, setting: &str) -> Result<T, ConfigError> {
    value
        .parse()
        .map_err(|_| ConfigError::new(setting, ConfigErrorKind::InvalidValue))
}

fn parse_bounded<T>(value: &str, setting: &str, minimum: T, maximum: T) -> Result<T, ConfigError>
where
    T: FromStr + Ord,
{
    let parsed = parse_value(value, setting)?;
    if !(minimum..=maximum).contains(&parsed) {
        return Err(ConfigError::new(setting, ConfigErrorKind::InvalidValue));
    }
    Ok(parsed)
}

fn parse_bool(value: &str, setting: &str) -> Result<bool, ConfigError> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(ConfigError::new(setting, ConfigErrorKind::InvalidValue)),
    }
}

fn origin_url(value: &str, setting: &str, environment: Environment) -> Result<Url, ConfigError> {
    let url =
        Url::parse(value).map_err(|_| ConfigError::new(setting, ConfigErrorKind::InvalidValue))?;
    let scheme_ok = matches!(url.scheme(), "http" | "https");
    let path_ok = matches!(url.path(), "" | "/");
    if !scheme_ok
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !path_ok
    {
        return Err(ConfigError::new(setting, ConfigErrorKind::InvalidValue));
    }
    if environment.is_production() && url.scheme() != "https" {
        return Err(ConfigError::new(
            setting,
            ConfigErrorKind::InsecureProductionValue,
        ));
    }
    Ok(url)
}

fn remote_url(value: &str, setting: &str, environment: Environment) -> Result<Url, ConfigError> {
    let url =
        Url::parse(value).map_err(|_| ConfigError::new(setting, ConfigErrorKind::InvalidValue))?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(ConfigError::new(setting, ConfigErrorKind::InvalidValue));
    }
    if environment.is_production() && url.scheme() != "https" {
        return Err(ConfigError::new(
            setting,
            ConfigErrorKind::InsecureProductionValue,
        ));
    }
    Ok(url)
}

fn parse_cidrs(value: &str) -> Result<Vec<IpNet>, ConfigError> {
    if value.is_empty() {
        return Ok(Vec::new());
    }
    let mut unique = BTreeSet::new();
    let mut result = Vec::new();
    for item in value.split(',') {
        let network = parse_value::<IpNet>(item, "LINEX_TRUSTED_PROXY_CIDRS")?;
        if network.prefix_len() == 0 || network.to_string() != item || !unique.insert(network) {
            return Err(ConfigError::new(
                "LINEX_TRUSTED_PROXY_CIDRS",
                ConfigErrorKind::InvalidValue,
            ));
        }
        result.push(network);
    }
    if IpNet::aggregate(&result)
        .iter()
        .any(|network| network.prefix_len() == 0)
    {
        return Err(ConfigError::new(
            "LINEX_TRUSTED_PROXY_CIDRS",
            ConfigErrorKind::InvalidValue,
        ));
    }
    Ok(result)
}

fn validate_log_filter(value: &str) -> Result<(), ConfigError> {
    let valid = !value.is_empty()
        && value.split(',').all(|directive| {
            let Some((target, level)) = directive.split_once('=') else {
                return false;
            };
            let target_ok = target == "linex_manager"
                || target
                    .strip_prefix("linex_manager::")
                    .is_some_and(|suffix| {
                        !suffix.is_empty()
                            && suffix.bytes().all(|byte| {
                                byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b':')
                            })
                    });
            target_ok && matches!(level, "off" | "error" | "warn" | "info" | "debug" | "trace")
        });
    if valid {
        Ok(())
    } else {
        Err(ConfigError::new(
            "LINEX_LOG_FILTER",
            ConfigErrorKind::InvalidValue,
        ))
    }
}

fn secret_text_pair(
    values: &BTreeMap<String, String>,
    inline_setting: &str,
    file_setting: &str,
    reader: &impl SecretReader,
) -> Result<Option<SecretText>, ConfigError> {
    let inline = optional(values, inline_setting);
    let file = optional(values, file_setting);
    if inline.is_some() && file.is_some() {
        return Err(ConfigError::new(
            inline_setting,
            ConfigErrorKind::ConflictingSources,
        ));
    }
    if let Some(value) = inline {
        if value.len() > MAX_SECRET_FILE_BYTES || value.contains('\0') {
            return Err(ConfigError::new(
                inline_setting,
                ConfigErrorKind::InvalidValue,
            ));
        }
        return Ok(Some(SecretText::new(inline_setting, value.to_owned())));
    }
    file.map_or(Ok(None), |path| {
        let mut bytes = read_secret_file(reader, Path::new(path), file_setting)?;
        if bytes.ends_with(b"\r\n") {
            bytes.truncate(bytes.len() - 2);
        } else if bytes.ends_with(b"\n") {
            bytes.truncate(bytes.len() - 1);
        }
        if bytes.is_empty() {
            return Err(ConfigError::new(file_setting, ConfigErrorKind::EmptySecret));
        }
        if bytes.contains(&0) {
            return Err(ConfigError::new(
                file_setting,
                ConfigErrorKind::InvalidEncoding,
            ));
        }
        let value = String::from_utf8(bytes)
            .map_err(|_| ConfigError::new(file_setting, ConfigErrorKind::InvalidEncoding))?;
        Ok(Some(SecretText::new(inline_setting, value)))
    })
}

fn secret_bytes_file(
    values: &BTreeMap<String, String>,
    setting: &str,
    reader: &impl SecretReader,
) -> Result<Option<SecretBytes>, ConfigError> {
    optional(values, setting).map_or(Ok(None), |path| {
        let bytes = read_secret_file(reader, Path::new(path), setting)?;
        if bytes.is_empty() {
            return Err(ConfigError::new(setting, ConfigErrorKind::EmptySecret));
        }
        Ok(Some(SecretBytes::new(setting, bytes)))
    })
}

fn read_secret_file(
    reader: &impl SecretReader,
    path: &Path,
    setting: &str,
) -> Result<Vec<u8>, ConfigError> {
    let bytes = reader
        .read_bounded(path, MAX_SECRET_FILE_BYTES)
        .map_err(|_| ConfigError::new(setting, ConfigErrorKind::UnreadableFile))?;
    if bytes.len() > MAX_SECRET_FILE_BYTES {
        return Err(ConfigError::new(setting, ConfigErrorKind::OversizedFile));
    }
    Ok(bytes)
}

fn validate_database_url(
    value: &SecretText,
    setting: &str,
    environment: Environment,
) -> Result<(), ConfigError> {
    let failure = value.expose_secret(|text| {
        let Ok(url) = Url::parse(text) else {
            return Some(ConfigErrorKind::InvalidValue);
        };
        if !matches!(url.scheme(), "postgres" | "postgresql")
            || !url.has_host()
            || url.path().len() <= 1
            || url.fragment().is_some()
        {
            return Some(ConfigErrorKind::InvalidValue);
        }
        if environment.is_production() {
            let ssl_modes = url
                .query_pairs()
                .filter(|(name, _)| name.eq_ignore_ascii_case("sslmode"))
                .map(|(_, mode)| mode)
                .collect::<Vec<_>>();
            if ssl_modes.len() != 1 || ssl_modes[0] != "verify-full" {
                return Some(ConfigErrorKind::InsecureProductionValue);
            }
        }
        None
    });
    match failure {
        Some(kind) => Err(ConfigError::new(setting, kind)),
        None => Ok(()),
    }
}

fn family_present(values: &BTreeMap<String, String>, settings: &[&str]) -> bool {
    settings
        .iter()
        .any(|setting| optional(values, setting).is_some())
}

fn load_s3(
    values: &BTreeMap<String, String>,
    reader: &impl SecretReader,
    environment: Environment,
) -> Result<Option<S3Config>, ConfigError> {
    let family = [
        "LINEX_S3_ENDPOINT",
        "LINEX_S3_REGION",
        "LINEX_S3_BUCKET",
        "LINEX_S3_PATH_STYLE",
        "LINEX_S3_ACCESS_KEY_ID",
        "LINEX_S3_ACCESS_KEY_ID_FILE",
        "LINEX_S3_SECRET_ACCESS_KEY",
        "LINEX_S3_SECRET_ACCESS_KEY_FILE",
    ];
    if !family_present(values, &family) {
        return Ok(None);
    }
    let endpoint = remote_url(
        required(values, "LINEX_S3_ENDPOINT")?,
        "LINEX_S3_ENDPOINT",
        environment,
    )?;
    let region = bounded_identifier(required(values, "LINEX_S3_REGION")?, "LINEX_S3_REGION")?;
    let bucket = bounded_identifier(required(values, "LINEX_S3_BUCKET")?, "LINEX_S3_BUCKET")?;
    let access_key_id = secret_text_pair(
        values,
        "LINEX_S3_ACCESS_KEY_ID",
        "LINEX_S3_ACCESS_KEY_ID_FILE",
        reader,
    )?
    .ok_or_else(|| ConfigError::new("LINEX_S3_ACCESS_KEY_ID", ConfigErrorKind::IncompleteFamily))?;
    let secret_access_key = secret_text_pair(
        values,
        "LINEX_S3_SECRET_ACCESS_KEY",
        "LINEX_S3_SECRET_ACCESS_KEY_FILE",
        reader,
    )?
    .ok_or_else(|| {
        ConfigError::new(
            "LINEX_S3_SECRET_ACCESS_KEY",
            ConfigErrorKind::IncompleteFamily,
        )
    })?;
    let path_style = parse_bool(
        optional(values, "LINEX_S3_PATH_STYLE").unwrap_or("false"),
        "LINEX_S3_PATH_STYLE",
    )?;
    Ok(Some(S3Config {
        endpoint,
        region,
        bucket,
        path_style,
        access_key_id,
        secret_access_key,
    }))
}

fn load_github(
    values: &BTreeMap<String, String>,
    reader: &impl SecretReader,
    environment: Environment,
) -> Result<(Option<GitHubOAuthConfig>, Option<GitHubAppConfig>), ConfigError> {
    let oauth_family = [
        "LINEX_GITHUB_OAUTH_CLIENT_ID",
        "LINEX_GITHUB_OAUTH_CLIENT_SECRET",
        "LINEX_GITHUB_OAUTH_CLIENT_SECRET_FILE",
        "LINEX_GITHUB_OAUTH_MODE",
        "LINEX_GITHUB_OAUTH_AUTHORIZE_URL",
        "LINEX_GITHUB_OAUTH_TOKEN_URL",
        "LINEX_GITHUB_OAUTH_API_URL",
    ];
    let app_family = [
        "LINEX_GITHUB_APP_ID",
        "LINEX_GITHUB_APP_CLIENT_ID",
        "LINEX_GITHUB_APP_CLIENT_SECRET",
        "LINEX_GITHUB_APP_CLIENT_SECRET_FILE",
        "LINEX_GITHUB_APP_PRIVATE_KEY_FILE",
        "LINEX_GITHUB_APP_WEBHOOK_SECRET",
        "LINEX_GITHUB_APP_WEBHOOK_SECRET_FILE",
    ];
    let oauth_present = family_present(values, &oauth_family);
    let app_present = family_present(values, &app_family);
    if environment.is_production() && !oauth_present {
        return Err(ConfigError::new(
            "LINEX_GITHUB_OAUTH_CLIENT_ID",
            ConfigErrorKind::Missing,
        ));
    }
    if !oauth_present && !app_present {
        return Ok((None, None));
    }
    let api_version = required(values, "LINEX_GITHUB_API_VERSION")?.to_owned();
    if !valid_date_version(&api_version) {
        return Err(ConfigError::new(
            "LINEX_GITHUB_API_VERSION",
            ConfigErrorKind::InvalidValue,
        ));
    }
    if api_version != linex_provider_github::GITHUB_APP_API_VERSION {
        return Err(ConfigError::new(
            "LINEX_GITHUB_API_VERSION",
            ConfigErrorKind::InvalidValue,
        ));
    }
    let oauth = oauth_present
        .then(|| load_github_oauth(values, reader, environment, api_version.clone()))
        .transpose()?;
    let app = app_present
        .then(|| load_github_app(values, reader, api_version))
        .transpose()?;
    Ok((oauth, app))
}

fn load_github_oauth(
    values: &BTreeMap<String, String>,
    reader: &impl SecretReader,
    environment: Environment,
    api_version: String,
) -> Result<GitHubOAuthConfig, ConfigError> {
    let client_id = bounded_identifier(
        required(values, "LINEX_GITHUB_OAUTH_CLIENT_ID")?,
        "LINEX_GITHUB_OAUTH_CLIENT_ID",
    )?;
    let client_secret = secret_text_pair(
        values,
        "LINEX_GITHUB_OAUTH_CLIENT_SECRET",
        "LINEX_GITHUB_OAUTH_CLIENT_SECRET_FILE",
        reader,
    )?
    .ok_or_else(|| {
        ConfigError::new(
            "LINEX_GITHUB_OAUTH_CLIENT_SECRET",
            ConfigErrorKind::IncompleteFamily,
        )
    })?;
    let mode = match optional(values, "LINEX_GITHUB_OAUTH_MODE").unwrap_or("github") {
        "github" => GitHubOAuthMode::GitHub,
        "fake" if !environment.is_production() => GitHubOAuthMode::Fake,
        "fake" => {
            return Err(ConfigError::new(
                "LINEX_GITHUB_OAUTH_MODE",
                ConfigErrorKind::InsecureProductionValue,
            ));
        }
        _ => {
            return Err(ConfigError::new(
                "LINEX_GITHUB_OAUTH_MODE",
                ConfigErrorKind::InvalidValue,
            ));
        }
    };
    let endpoints = load_github_oauth_endpoints(values, environment, mode)?;
    Ok(GitHubOAuthConfig {
        client_id,
        client_secret,
        api_version,
        mode,
        authorize_url: endpoints.authorize,
        token_url: endpoints.token,
        api_url: endpoints.api,
    })
}

struct GitHubOAuthEndpointOverrides {
    authorize: Option<Url>,
    token: Option<Url>,
    api: Option<Url>,
}

fn load_github_oauth_endpoints(
    values: &BTreeMap<String, String>,
    environment: Environment,
    mode: GitHubOAuthMode,
) -> Result<GitHubOAuthEndpointOverrides, ConfigError> {
    let names = [
        "LINEX_GITHUB_OAUTH_AUTHORIZE_URL",
        "LINEX_GITHUB_OAUTH_TOKEN_URL",
        "LINEX_GITHUB_OAUTH_API_URL",
    ];
    let endpoint_present = names.iter().any(|name| optional(values, name).is_some());
    if mode == GitHubOAuthMode::GitHub && endpoint_present {
        return Err(ConfigError::new(
            names[0],
            if environment.is_production() {
                ConfigErrorKind::InsecureProductionValue
            } else {
                ConfigErrorKind::InvalidValue
            },
        ));
    }
    if mode == GitHubOAuthMode::GitHub {
        return Ok(GitHubOAuthEndpointOverrides {
            authorize: None,
            token: None,
            api: None,
        });
    }
    Ok(GitHubOAuthEndpointOverrides {
        authorize: Some(remote_url(
            required(values, names[0])?,
            names[0],
            environment,
        )?),
        token: Some(remote_url(
            required(values, names[1])?,
            names[1],
            environment,
        )?),
        api: Some(remote_url(
            required(values, names[2])?,
            names[2],
            environment,
        )?),
    })
}

fn load_github_app(
    values: &BTreeMap<String, String>,
    reader: &impl SecretReader,
    api_version: String,
) -> Result<GitHubAppConfig, ConfigError> {
    let app_id = parse_bounded(
        required(values, "LINEX_GITHUB_APP_ID")?,
        "LINEX_GITHUB_APP_ID",
        1_u64,
        i64::MAX.cast_unsigned(),
    )?;
    let client_id = bounded_identifier(
        required(values, "LINEX_GITHUB_APP_CLIENT_ID")?,
        "LINEX_GITHUB_APP_CLIENT_ID",
    )?;
    let client_secret = secret_text_pair(
        values,
        "LINEX_GITHUB_APP_CLIENT_SECRET",
        "LINEX_GITHUB_APP_CLIENT_SECRET_FILE",
        reader,
    )?
    .ok_or_else(|| {
        ConfigError::new(
            "LINEX_GITHUB_APP_CLIENT_SECRET",
            ConfigErrorKind::IncompleteFamily,
        )
    })?;
    let app_private_key = secret_bytes_file(values, "LINEX_GITHUB_APP_PRIVATE_KEY_FILE", reader)?
        .ok_or_else(|| {
        ConfigError::new(
            "LINEX_GITHUB_APP_PRIVATE_KEY_FILE",
            ConfigErrorKind::IncompleteFamily,
        )
    })?;
    let app_webhook_secret = secret_text_pair(
        values,
        "LINEX_GITHUB_APP_WEBHOOK_SECRET",
        "LINEX_GITHUB_APP_WEBHOOK_SECRET_FILE",
        reader,
    )?
    .ok_or_else(|| {
        ConfigError::new(
            "LINEX_GITHUB_APP_WEBHOOK_SECRET",
            ConfigErrorKind::IncompleteFamily,
        )
    })?;
    Ok(GitHubAppConfig {
        app_id,
        client_id,
        client_secret,
        app_private_key,
        app_webhook_secret,
        api_version,
    })
}

fn load_hetzner(
    values: &BTreeMap<String, String>,
    reader: &impl SecretReader,
) -> Result<Option<HetznerConfig>, ConfigError> {
    let family = [
        "LINEX_HETZNER_API_TOKEN",
        "LINEX_HETZNER_API_TOKEN_FILE",
        "LINEX_HETZNER_DEFAULT_LOCATION",
        "LINEX_HETZNER_DEFAULT_IMAGE",
        "LINEX_HETZNER_NETWORK_IDS",
        "LINEX_HETZNER_FIREWALL_IDS",
    ];
    if !family_present(values, &family) {
        return Ok(None);
    }
    let api_token = secret_text_pair(
        values,
        "LINEX_HETZNER_API_TOKEN",
        "LINEX_HETZNER_API_TOKEN_FILE",
        reader,
    )?
    .ok_or_else(|| {
        ConfigError::new("LINEX_HETZNER_API_TOKEN", ConfigErrorKind::IncompleteFamily)
    })?;
    Ok(Some(HetznerConfig {
        api_token,
        default_location: bounded_identifier(
            required(values, "LINEX_HETZNER_DEFAULT_LOCATION")?,
            "LINEX_HETZNER_DEFAULT_LOCATION",
        )?,
        default_image: bounded_identifier(
            required(values, "LINEX_HETZNER_DEFAULT_IMAGE")?,
            "LINEX_HETZNER_DEFAULT_IMAGE",
        )?,
        network_ids: parse_id_list(
            required(values, "LINEX_HETZNER_NETWORK_IDS")?,
            "LINEX_HETZNER_NETWORK_IDS",
            false,
        )?,
        firewall_ids: parse_id_list(
            required(values, "LINEX_HETZNER_FIREWALL_IDS")?,
            "LINEX_HETZNER_FIREWALL_IDS",
            false,
        )?,
    }))
}

fn load_encryption(
    values: &BTreeMap<String, String>,
    reader: &impl SecretReader,
    environment: Environment,
) -> Result<Option<EncryptionConfig>, ConfigError> {
    let version = optional(values, "LINEX_ENCRYPTION_ACTIVE_KEY_VERSION");
    let key = secret_bytes_file(values, ENCRYPTION_ACTIVE_KEY_FILE, reader)?;
    let previous = optional(values, "LINEX_ENCRYPTION_PREVIOUS_KEY_FILES");
    if version.is_none() && key.is_none() && previous.is_none() {
        if environment.is_production() {
            return Err(ConfigError::new(
                "LINEX_ENCRYPTION_ACTIVE_KEY_VERSION",
                ConfigErrorKind::Missing,
            ));
        }
        return Ok(None);
    }
    let active_version = bounded_identifier(
        version.ok_or_else(|| {
            ConfigError::new(
                "LINEX_ENCRYPTION_ACTIVE_KEY_VERSION",
                ConfigErrorKind::IncompleteFamily,
            )
        })?,
        "LINEX_ENCRYPTION_ACTIVE_KEY_VERSION",
    )?;
    let active_key = key.ok_or_else(|| {
        ConfigError::new(
            ENCRYPTION_ACTIVE_KEY_FILE,
            ConfigErrorKind::IncompleteFamily,
        )
    })?;
    let previous_keys = load_previous_keys(values, reader, &active_version)?;
    Ok(Some(EncryptionConfig {
        active_version,
        active_key,
        previous_keys,
    }))
}

fn load_previous_keys(
    values: &BTreeMap<String, String>,
    reader: &impl SecretReader,
    active_version: &str,
) -> Result<BTreeMap<String, SecretBytes>, ConfigError> {
    let setting = "LINEX_ENCRYPTION_PREVIOUS_KEY_FILES";
    let Some(value) = optional(values, setting) else {
        return Ok(BTreeMap::new());
    };
    let entries = value.split(',').collect::<Vec<_>>();
    if entries.len() > MAX_PREVIOUS_ENCRYPTION_KEYS {
        return Err(ConfigError::new(setting, ConfigErrorKind::InvalidValue));
    }
    let mut result = BTreeMap::new();
    let mut total_bytes = 0_usize;
    for entry in entries {
        let Some((version, path)) = entry.split_once('=') else {
            return Err(ConfigError::new(setting, ConfigErrorKind::InvalidValue));
        };
        let version = bounded_identifier(version, setting)?;
        if version == active_version || path.is_empty() || result.contains_key(&version) {
            return Err(ConfigError::new(setting, ConfigErrorKind::InvalidValue));
        }
        let bytes = read_secret_file(reader, &PathBuf::from(path), setting)?;
        if bytes.is_empty() {
            return Err(ConfigError::new(setting, ConfigErrorKind::EmptySecret));
        }
        total_bytes = total_bytes
            .checked_add(bytes.len())
            .filter(|total| *total <= MAX_PREVIOUS_ENCRYPTION_KEY_BYTES)
            .ok_or_else(|| ConfigError::new(setting, ConfigErrorKind::InvalidValue))?;
        result.insert(version, SecretBytes::new(setting, bytes));
    }
    Ok(result)
}

fn load_codex(
    values: &BTreeMap<String, String>,
    environment: Environment,
) -> Result<Option<CodexConfig>, ConfigError> {
    let version = optional(values, "LINEX_CODEX_CLI_VERSION");
    let source = optional(values, "LINEX_CODEX_CLI_UPDATE_SOURCE");
    let executable = optional_path(values, "LINEX_CODEX_CLI_PATH")?;
    let directory = optional_path(values, "LINEX_CODEX_AUTH_DIRECTORY")?;
    if executable.is_some() != directory.is_some() {
        return Err(ConfigError::new(
            if executable.is_some() {
                "LINEX_CODEX_AUTH_DIRECTORY"
            } else {
                "LINEX_CODEX_CLI_PATH"
            },
            ConfigErrorKind::IncompleteFamily,
        ));
    }
    if version.is_none() && source.is_none() && executable.is_none() {
        return Ok(None);
    }
    Ok(Some(CodexConfig {
        cli_version: bounded_identifier(
            version.ok_or_else(|| {
                ConfigError::new("LINEX_CODEX_CLI_VERSION", ConfigErrorKind::IncompleteFamily)
            })?,
            "LINEX_CODEX_CLI_VERSION",
        )?,
        update_source: remote_url(
            source.ok_or_else(|| {
                ConfigError::new(
                    "LINEX_CODEX_CLI_UPDATE_SOURCE",
                    ConfigErrorKind::IncompleteFamily,
                )
            })?,
            "LINEX_CODEX_CLI_UPDATE_SOURCE",
            environment,
        )?,
        auth_executable: executable,
        auth_directory: directory,
    }))
}

fn optional_path(
    values: &BTreeMap<String, String>,
    setting: &'static str,
) -> Result<Option<PathBuf>, ConfigError> {
    optional(values, setting)
        .map(|value| {
            let path = PathBuf::from(value);
            if !path.is_absolute() || value.len() > 4096 || value.chars().any(char::is_control) {
                return Err(ConfigError::new(setting, ConfigErrorKind::InvalidValue));
            }
            Ok(path)
        })
        .transpose()
}

fn load_worker(values: &BTreeMap<String, String>) -> Result<Option<WorkerConfig>, ConfigError> {
    let protocol = optional(values, "LINEX_WORKER_PROTOCOL_VERSION");
    let image = optional(values, "LINEX_WORKER_IMAGE_VERSION");
    if protocol.is_none() && image.is_none() {
        return Ok(None);
    }
    Ok(Some(WorkerConfig {
        protocol_version: parse_bounded(
            protocol.ok_or_else(|| {
                ConfigError::new(
                    "LINEX_WORKER_PROTOCOL_VERSION",
                    ConfigErrorKind::IncompleteFamily,
                )
            })?,
            "LINEX_WORKER_PROTOCOL_VERSION",
            1_u32,
            u32::MAX,
        )?,
        image_version: bounded_identifier(
            image.ok_or_else(|| {
                ConfigError::new(
                    "LINEX_WORKER_IMAGE_VERSION",
                    ConfigErrorKind::IncompleteFamily,
                )
            })?,
            "LINEX_WORKER_IMAGE_VERSION",
        )?,
    }))
}

fn load_session(
    values: &BTreeMap<String, String>,
    environment: Environment,
) -> Result<SessionConfig, ConfigError> {
    let cookie_name = optional(values, "LINEX_SESSION_COOKIE_NAME")
        .unwrap_or(if environment.is_production() {
            "__Host-linex_session"
        } else {
            "linex_session"
        })
        .to_owned();
    if cookie_name.is_empty()
        || cookie_name.len() > 128
        || !cookie_name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
    {
        return Err(ConfigError::new(
            "LINEX_SESSION_COOKIE_NAME",
            ConfigErrorKind::InvalidValue,
        ));
    }
    if optional(values, "LINEX_SESSION_COOKIE_DOMAIN").is_some() {
        return Err(ConfigError::new(
            "LINEX_SESSION_COOKIE_DOMAIN",
            ConfigErrorKind::InvalidValue,
        ));
    }
    let cookie_secure = optional(values, "LINEX_SESSION_COOKIE_SECURE").map_or_else(
        || Ok(environment.is_production()),
        |value| parse_bool(value, "LINEX_SESSION_COOKIE_SECURE"),
    )?;
    if environment.is_production() && !cookie_secure {
        return Err(ConfigError::new(
            "LINEX_SESSION_COOKIE_SECURE",
            ConfigErrorKind::InsecureProductionValue,
        ));
    }
    if environment.is_production() && !cookie_name.starts_with("__Host-") {
        return Err(ConfigError::new(
            "LINEX_SESSION_COOKIE_NAME",
            ConfigErrorKind::InsecureProductionValue,
        ));
    }
    if cookie_name.starts_with("__Host-") && !cookie_secure {
        return Err(ConfigError::new(
            "LINEX_SESSION_COOKIE_NAME",
            ConfigErrorKind::InvalidValue,
        ));
    }
    let inactivity_seconds = parse_bounded(
        optional(values, "LINEX_SESSION_INACTIVITY_TIMEOUT_SECONDS").unwrap_or("604800"),
        "LINEX_SESSION_INACTIVITY_TIMEOUT_SECONDS",
        1_u64,
        604_800,
    )?;
    let absolute_seconds = parse_bounded(
        optional(values, "LINEX_SESSION_ABSOLUTE_LIFETIME_SECONDS").unwrap_or("2592000"),
        "LINEX_SESSION_ABSOLUTE_LIFETIME_SECONDS",
        1_u64,
        2_592_000,
    )?;
    if absolute_seconds <= inactivity_seconds {
        return Err(ConfigError::new(
            "LINEX_SESSION_ABSOLUTE_LIFETIME_SECONDS",
            ConfigErrorKind::InvalidValue,
        ));
    }
    Ok(SessionConfig {
        cookie_name,
        cookie_secure,
        inactivity_timeout: Duration::from_secs(inactivity_seconds),
        absolute_lifetime: Duration::from_secs(absolute_seconds),
    })
}

fn bounded_identifier(value: &str, setting: &str) -> Result<String, ConfigError> {
    if value.is_empty()
        || value.len() > 255
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(ConfigError::new(setting, ConfigErrorKind::InvalidValue));
    }
    Ok(value.to_owned())
}

fn parse_id_list(value: &str, setting: &str, allow_empty: bool) -> Result<Vec<u64>, ConfigError> {
    if value.is_empty() {
        return if allow_empty {
            Ok(Vec::new())
        } else {
            Err(ConfigError::new(setting, ConfigErrorKind::InvalidValue))
        };
    }
    let mut unique = BTreeSet::new();
    let mut result = Vec::new();
    for item in value.split(',') {
        let id = parse_bounded(item, setting, 1_u64, u64::MAX)?;
        if !unique.insert(id) {
            return Err(ConfigError::new(setting, ConfigErrorKind::InvalidValue));
        }
        result.push(id);
    }
    Ok(result)
}

fn parse_platform_admin_ids(
    value: &str,
    setting: &str,
    allow_empty: bool,
) -> Result<Vec<i64>, ConfigError> {
    if value.is_empty() {
        return if allow_empty {
            Ok(Vec::new())
        } else {
            Err(ConfigError::new(setting, ConfigErrorKind::InvalidValue))
        };
    }
    let mut unique = BTreeSet::new();
    for item in value.split(',') {
        let id = parse_bounded(item, setting, 1_i64, i64::MAX)?;
        if !unique.insert(id) || unique.len() > 32 {
            return Err(ConfigError::new(setting, ConfigErrorKind::InvalidValue));
        }
    }
    Ok(unique.into_iter().collect())
}

fn valid_date_version(value: &str) -> bool {
    let bytes = value.as_bytes();
    if !(bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| matches!(index, 4 | 7) || byte.is_ascii_digit()))
    {
        return false;
    }
    let year = value[0..4].parse::<u16>().unwrap_or_default();
    let month = value[5..7].parse::<u8>().unwrap_or_default();
    let day = value[8..10].parse::<u8>().unwrap_or_default();
    let leap_year =
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let maximum_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap_year => 29,
        2 => 28,
        _ => return false,
    };
    day > 0 && day <= maximum_day
}
