//! Opaque, redacted PostgreSQL connection options.

use std::{fmt, str::FromStr};

use sqlx::{
    ConnectOptions,
    postgres::{PgConnectOptions, PgSslMode},
};

use crate::{PersistenceError, PersistenceErrorKind};

/// Transport policy selected from the already validated deployment environment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionSecurity {
    Local,
    Production,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Endpoint {
    host: String,
    socket: Option<String>,
    port: u16,
    database: Option<String>,
}

struct PrivateOptions {
    connect: PgConnectOptions,
    endpoint: Endpoint,
}

impl PrivateOptions {
    fn parse(
        url: &str,
        security: ConnectionSecurity,
        application_name: &'static str,
    ) -> Result<Self, PersistenceError> {
        let mut connect = PgConnectOptions::from_str(url)
            .map_err(|_| PersistenceError::new(PersistenceErrorKind::InvalidConfiguration))?;
        if security == ConnectionSecurity::Production {
            connect = connect.ssl_mode(PgSslMode::VerifyFull);
        }
        connect = connect
            .application_name(application_name)
            .options([
                ("timezone", "UTC"),
                ("search_path", "pg_catalog,linex"),
                ("row_security", "on"),
            ])
            .disable_statement_logging();

        if security == ConnectionSecurity::Production
            && !matches!(connect.get_ssl_mode(), PgSslMode::VerifyFull)
        {
            return Err(PersistenceError::new(
                PersistenceErrorKind::InvalidConfiguration,
            ));
        }

        let endpoint = Endpoint {
            host: connect.get_host().to_owned(),
            socket: connect
                .get_socket()
                .map(|path| path.to_string_lossy().into_owned()),
            port: connect.get_port(),
            database: connect.get_database().map(str::to_owned),
        };
        Ok(Self { connect, endpoint })
    }
}

/// Runtime service connection options. Formatting never reveals endpoint or identity data.
pub struct RuntimeDatabaseOptions(PrivateOptions);

impl RuntimeDatabaseOptions {
    /// Parse and immediately copy a scoped deployment secret into driver-owned options.
    ///
    /// # Errors
    ///
    /// Returns a value-free invalid-configuration category if the driver cannot
    /// parse the URL or verified production TLS cannot be installed.
    pub fn parse(url: &str, security: ConnectionSecurity) -> Result<Self, PersistenceError> {
        PrivateOptions::parse(url, security, "linex-manager").map(|mut options| {
            // Short RLS-scoped transactions can plan several policy branches.
            // Keep their cold request cost independent of LLVM compilation.
            options.connect = options.connect.options([("jit", "off")]);
            Self(options)
        })
    }

    pub(crate) fn connect(&self) -> &PgConnectOptions {
        &self.0.connect
    }

    pub(crate) fn into_connect(self) -> PgConnectOptions {
        self.0.connect
    }

    pub(crate) fn same_endpoint(&self, migration: &MigrationDatabaseOptions) -> bool {
        self.0.endpoint == migration.0.endpoint
    }
}

impl fmt::Debug for RuntimeDatabaseOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RuntimeDatabaseOptions")
            .field("value", &"<redacted>")
            .finish()
    }
}

/// Explicit migration connection options, never required by the service path.
pub struct MigrationDatabaseOptions(PrivateOptions);

impl MigrationDatabaseOptions {
    /// Parse and immediately copy a scoped deployment secret into driver-owned options.
    ///
    /// # Errors
    ///
    /// Returns a value-free invalid-configuration category if the driver cannot
    /// parse the URL or verified production TLS cannot be installed.
    pub fn parse(url: &str, security: ConnectionSecurity) -> Result<Self, PersistenceError> {
        PrivateOptions::parse(url, security, "linex-migrator").map(Self)
    }

    pub(crate) fn connect(&self) -> &PgConnectOptions {
        &self.0.connect
    }
}

impl fmt::Debug for MigrationDatabaseOptions {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MigrationDatabaseOptions")
            .field("value", &"<redacted>")
            .finish()
    }
}
