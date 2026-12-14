//! Composition adapter from PostgreSQL readiness to the public health seam.

use std::{future::Future, pin::Pin, sync::Arc};

use linex_application::connections::ConnectionRepository;
use linex_persistence_postgres::{PostgresPersistence, ReadinessState};

use crate::http::health::{ProbeStatus, ReadinessProbe};

/// Real database readiness probe backed by the PostgreSQL adapter.
#[derive(Clone)]
pub struct PostgresReadinessProbe {
    persistence: Arc<PostgresPersistence>,
    key_versions: Vec<String>,
}

impl PostgresReadinessProbe {
    #[must_use]
    pub fn new(persistence: PostgresPersistence) -> Self {
        Self {
            persistence: Arc::new(persistence),
            key_versions: Vec::new(),
        }
    }

    #[must_use]
    pub fn from_shared(persistence: Arc<PostgresPersistence>) -> Self {
        Self {
            persistence,
            key_versions: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_key_versions(mut self, versions: Vec<String>) -> Self {
        self.key_versions = versions;
        self
    }
}

impl std::fmt::Debug for PostgresReadinessProbe {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PostgresReadinessProbe")
            .field("persistence", &"<redacted PostgreSQL adapter>")
            .finish()
    }
}

impl ReadinessProbe for PostgresReadinessProbe {
    fn check(&self) -> Pin<Box<dyn Future<Output = ProbeStatus> + Send + '_>> {
        Box::pin(async move {
            tokio::time::timeout(std::time::Duration::from_secs(3), async {
                match self.persistence.readiness().await {
                    ReadinessState::Ready => match self.persistence.required_key_versions().await {
                        Ok(required) if required.iter().all(|v| self.key_versions.contains(v)) => {
                            ProbeStatus::Healthy
                        }
                        _ => ProbeStatus::Unhealthy,
                    },
                    ReadinessState::Unavailable => ProbeStatus::Unavailable,
                    ReadinessState::NotReady(reason) => {
                        tracing::warn!(
                            target: "linex_manager",
                            readiness_reason = reason.as_str(),
                            "postgresql_readiness_check"
                        );
                        ProbeStatus::Unhealthy
                    }
                }
            })
            .await
            .unwrap_or(ProbeStatus::Unavailable)
        })
    }
}
