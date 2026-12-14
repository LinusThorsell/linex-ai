use std::{future::Future, time::Duration};

use linex_application::{
    TenancyFailure,
    codex_credentials::{
        CredentialCandidate, DEVICE_HEARTBEAT_SECONDS, DeviceFailure, DeviceLease,
    },
    connections::{ConnectionAuthority, ConnectionHealth},
};
use tokio::{
    sync::watch,
    time::{Instant, interval_at, timeout},
};

use super::CodexApi;

impl CodexApi {
    pub(super) async fn run_attempt(self, authority: ConnectionAuthority, lease: DeviceLease) {
        let mut stopped = self.stopped.clone();
        let result = self
            .with_lease(
                &authority,
                lease,
                &mut stopped,
                self.device_flow(&authority, lease),
            )
            .await;
        let finished = self
            .service
            .repository
            .finish_device_attempt(authority.clone(), lease, result)
            .await;
        if matches!(
            finished,
            Err(TenancyFailure::Forbidden
                | TenancyFailure::NotFound
                | TenancyFailure::OrganizationSuspended)
        ) {
            let _ = self
                .service
                .repository
                .reject_revoked_device_attempt(authority, lease)
                .await;
        }
    }

    async fn device_flow(
        &self,
        authority: &ConnectionAuthority,
        lease: DeviceLease,
    ) -> Result<CredentialCandidate, DeviceFailure> {
        let org = authority.organization_id().map_err(storage)?;
        let mut login = self
            .service
            .provider
            .begin_device_login(lease.attempt)
            .await
            .map_err(DeviceFailure::Provider)?;
        let challenge = self
            .service
            .seal_challenge(org, lease.attempt, &login.code)
            .map_err(storage)?;
        self.service
            .repository
            .publish_device_challenge(authority.clone(), lease, challenge)
            .await
            .map_err(storage)?;
        drop(login.code);
        let result = login
            .process
            .finish()
            .await
            .map_err(DeviceFailure::Provider)?;
        self.service.seal_device_login(org, result).map_err(storage)
    }

    async fn with_lease<T>(
        &self,
        authority: &ConnectionAuthority,
        lease: DeviceLease,
        stopped: &mut watch::Receiver<bool>,
        work: impl Future<Output = Result<T, DeviceFailure>>,
    ) -> Result<T, DeviceFailure> {
        if *stopped.borrow() {
            return Err(DeviceFailure::RestartRequired);
        }
        let interval = Duration::from_secs(DEVICE_HEARTBEAT_SECONDS);
        let mut heartbeat = interval_at(Instant::now() + interval, interval);
        let mut work = std::pin::pin!(work);
        loop {
            tokio::select! {
                biased;
                _ = stopped.changed() => return Err(DeviceFailure::RestartRequired),
                () = async { heartbeat.tick().await; } => {
                    let renewed = timeout(
                        interval,
                        self.service.repository.renew_device_attempt(authority.clone(), lease),
                    ).await.map_err(|_| DeviceFailure::RestartRequired)?;
                    renewed.map_err(storage)?;
                }
                result = &mut work => return result,
            }
        }
    }
}

fn storage(failure: TenancyFailure) -> DeviceFailure {
    match failure {
        TenancyFailure::InvalidTransition => DeviceFailure::RestartRequired,
        TenancyFailure::RevisionConflict => DeviceFailure::RevisionConflict,
        TenancyFailure::NotFound
        | TenancyFailure::Forbidden
        | TenancyFailure::OrganizationSuspended => DeviceFailure::Forbidden,
        _ => DeviceFailure::Provider(ConnectionHealth::Unavailable),
    }
}
