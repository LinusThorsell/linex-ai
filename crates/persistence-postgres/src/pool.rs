//! Bounded runtime pool and fresh readiness verification.

use std::{fmt, time::Duration};

use sqlx::{PgPool, postgres::PgPoolOptions};

use crate::{
    PersistenceError, PersistenceErrorKind, RuntimeDatabaseOptions,
    compatibility::{verify_history, verify_runtime_installation, verify_server_and_session},
};

const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);
const IDLE_TIMEOUT: Duration = Duration::from_mins(10);
const MAX_LIFETIME: Duration = Duration::from_mins(30);
const READINESS_TIMEOUT: Duration = Duration::from_secs(3);
const INITIALIZE_CONTEXT: &str = "SELECT \
    pg_catalog.set_config('linex.context_mode', '', false), \
    pg_catalog.set_config('linex.organization_id', '', false), \
    pg_catalog.set_config('linex.user_id', '', false), \
    pg_catalog.set_config('linex.system_actor', '', false), \
    pg_catalog.set_config('linex.platform_admin_id', '', false), \
    pg_catalog.set_config('linex.correlation_id', '', false), \
    pg_catalog.set_config('linex.bootstrap_operation', '', false), \
    pg_catalog.set_config('linex.eligible_email', '', false)";

/// Deliberately small runtime pool configuration surface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RuntimePoolConfig {
    max_connections: u32,
}

/// Session durations supplied by validated Manager configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SessionPolicy {
    pub(crate) inactivity_timeout: Duration,
    pub(crate) absolute_lifetime: Duration,
}

impl SessionPolicy {
    /// # Errors
    ///
    /// Rejects zero, inverted, or spec-exceeding durations.
    pub fn new(
        inactivity_timeout: Duration,
        absolute_lifetime: Duration,
    ) -> Result<Self, PersistenceError> {
        if inactivity_timeout.is_zero()
            || inactivity_timeout > Duration::from_hours(168)
            || absolute_lifetime <= inactivity_timeout
            || absolute_lifetime > Duration::from_hours(720)
        {
            return Err(PersistenceError::new(
                PersistenceErrorKind::InvalidConfiguration,
            ));
        }
        Ok(Self {
            inactivity_timeout,
            absolute_lifetime,
        })
    }
}

impl Default for SessionPolicy {
    fn default() -> Self {
        Self {
            inactivity_timeout: Duration::from_hours(168),
            absolute_lifetime: Duration::from_hours(720),
        }
    }
}

impl RuntimePoolConfig {
    pub const DEFAULT_MAX_CONNECTIONS: u32 = 10;
    pub const MAX_CONNECTIONS: u32 = 100;

    /// # Errors
    ///
    /// Returns an invalid-configuration category outside the supported range.
    pub fn new(max_connections: u32) -> Result<Self, PersistenceError> {
        if !(1..=Self::MAX_CONNECTIONS).contains(&max_connections) {
            return Err(PersistenceError::new(
                PersistenceErrorKind::InvalidConfiguration,
            ));
        }
        Ok(Self { max_connections })
    }

    #[must_use]
    pub const fn max_connections(self) -> u32 {
        self.max_connections
    }
}

impl Default for RuntimePoolConfig {
    fn default() -> Self {
        Self {
            max_connections: Self::DEFAULT_MAX_CONNECTIONS,
        }
    }
}

/// Safe readiness outcome. The failure category contains no database detail.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadinessState {
    Ready,
    Unavailable,
    NotReady(PersistenceErrorKind),
}

/// PostgreSQL persistence adapter. Its raw pool is intentionally private.
pub struct PostgresPersistence {
    pub(crate) pool: PgPool,
    pub(crate) session_policy: SessionPolicy,
    pub(crate) settings_defaults: linex_domain::SettingsDefaults,
    pub(crate) plane_ingestion_available: bool,
    pub(crate) script_syntax:
        Option<std::sync::Arc<dyn linex_application::project_settings::ScriptSyntaxValidator>>,
}

impl fmt::Debug for PostgresPersistence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PostgresPersistence")
            .field("pool", &"<redacted PostgreSQL pool>")
            .finish()
    }
}

impl PostgresPersistence {
    /// Build a lazy runtime pool. No connection or migration occurs here.
    ///
    /// # Errors
    ///
    /// Returns a value-free persistence category if the pool configuration
    /// cannot be constructed.
    pub fn connect_lazy(
        options: RuntimeDatabaseOptions,
        config: RuntimePoolConfig,
    ) -> Result<Self, PersistenceError> {
        let pool = PgPoolOptions::new()
            .min_connections(0)
            .max_connections(config.max_connections())
            .acquire_timeout(ACQUIRE_TIMEOUT)
            .idle_timeout(Some(IDLE_TIMEOUT))
            .max_lifetime(Some(MAX_LIFETIME))
            .test_before_acquire(true)
            .after_connect(|connection, _metadata| {
                Box::pin(async move {
                    sqlx::query(INITIALIZE_CONTEXT).execute(connection).await?;
                    Ok(())
                })
            })
            .connect_lazy_with(options.into_connect());
        Ok(Self {
            pool,
            session_policy: SessionPolicy::default(),
            settings_defaults: linex_domain::SettingsDefaults::v1(1, 7_200),
            plane_ingestion_available: false,
            script_syntax: None,
        })
    }

    /// Inject trusted platform defaults and bounded script parser. No public
    /// request may select either dependency.
    #[must_use]
    pub fn with_project_settings(
        mut self,
        defaults: linex_domain::SettingsDefaults,
        syntax: std::sync::Arc<dyn linex_application::project_settings::ScriptSyntaxValidator>,
    ) -> Self {
        self.settings_defaults = defaults;
        self.script_syntax = Some(syntax);
        self
    }

    /// Configure the Manager capability already assembled for this process.
    #[must_use]
    pub const fn with_plane_ingestion(mut self, available: bool) -> Self {
        self.plane_ingestion_available = available;
        self
    }

    /// Build the runtime adapter with the validated final-format session policy.
    ///
    /// # Errors
    ///
    /// Returns a value-free persistence category if the pool configuration
    /// cannot be constructed.
    pub fn connect_lazy_with_session_policy(
        options: RuntimeDatabaseOptions,
        config: RuntimePoolConfig,
        session_policy: SessionPolicy,
    ) -> Result<Self, PersistenceError> {
        let mut persistence = Self::connect_lazy(options, config)?;
        persistence.session_policy = session_policy;
        Ok(persistence)
    }

    /// Execute a new bounded compatibility check for this request.
    pub async fn readiness(&self) -> ReadinessState {
        let result = tokio::time::timeout(READINESS_TIMEOUT, async {
            let mut connection = self
                .pool
                .acquire()
                .await
                .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?;
            verify_server_and_session(&mut connection).await?;
            verify_runtime_installation(&mut connection).await?;
            verify_history(&mut connection).await?;
            Ok::<_, PersistenceError>(())
        })
        .await;

        match result {
            Err(_) => ReadinessState::Unavailable,
            Ok(Err(error)) if error.kind() == PersistenceErrorKind::Unavailable => {
                ReadinessState::Unavailable
            }
            Ok(Err(error)) => ReadinessState::NotReady(error.kind()),
            Ok(Ok(())) => ReadinessState::Ready,
        }
    }

    /// Close all pooled connections during orderly shutdown or tests.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    #[cfg(test)]
    pub(crate) fn test_pool(&self) -> &PgPool {
        &self.pool
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn pool_bounds_are_explicit() {
        assert_eq!(RuntimePoolConfig::default().max_connections(), 10);
        assert!(RuntimePoolConfig::new(1).is_ok());
        assert!(RuntimePoolConfig::new(100).is_ok());
        assert!(RuntimePoolConfig::new(0).is_err());
        assert!(RuntimePoolConfig::new(101).is_err());
    }
}
