//! Local deployment administration and resumable Manager rotation worker.

use std::{
    collections::BTreeSet,
    io::{IsTerminal as _, Read as _},
    sync::Arc,
    time::Duration,
};

use ::time::{OffsetDateTime, format_description::well_known::Rfc3339};
use linex_application::{
    AuthenticatedIdentityRepository, AuthenticatedUserContext, SessionAuthenticator,
    SessionVerifierHash,
    connections::ConnectionRepository,
    key_lifecycle::{
        BackupEvidence, BackupEvidenceKind, CredentialRekey as _, KeyLifecycleAuthority,
        KeyLifecycleFailure as Failure, RotationReason,
    },
};
use linex_domain::{CorrelationId, GitHubUserId, UtcTimestamp};
use linex_manager::{
    auth::{decode_cookie_secret, hash_secret},
    config::ManagerConfig,
    encryption::Keyring,
};
use linex_persistence_postgres::{PostgresPersistence, ReadinessState};
use serde_json::json;
use tokio::{sync::watch, time};
use zeroize::Zeroizing;

use crate::{StartupError, runtime_persistence};

pub(super) async fn startup_keyring(
    config: &ManagerConfig,
    repository: Option<&PostgresPersistence>,
) -> Result<Option<Arc<Keyring>>, StartupError> {
    let keyring = config
        .encryption
        .as_ref()
        .map(Keyring::from_config)
        .transpose()
        .map_err(|_| StartupError::Encryption)?
        .map(Arc::new);
    if let Some(repository) = repository {
        if repository.readiness().await == ReadinessState::Ready {
            require_mounted_inventory(repository, keyring.as_deref()).await?;
        } else if !repository.encryption_inventory_uninitialized().await? {
            return Err(StartupError::Encryption);
        }
    }
    Ok(keyring)
}

async fn require_mounted_inventory(
    repository: &PostgresPersistence,
    keyring: Option<&Keyring>,
) -> Result<(), StartupError> {
    let required = repository
        .required_key_versions()
        .await
        .map_err(|_| StartupError::Encryption)?;
    if required
        .iter()
        .any(|version| !keyring.is_some_and(|ring| ring.supports(version)))
    {
        return Err(StartupError::Encryption);
    }
    Ok(())
}

pub(super) async fn command(arguments: Vec<String>) -> Result<(), StartupError> {
    let config = ManagerConfig::from_process_environment()?.config;
    let repository = runtime_persistence(&config, false)?.ok_or(StartupError::Encryption)?;
    if repository.readiness().await != ReadinessState::Ready {
        return Err(StartupError::KeyLifecycle(Failure::Unavailable));
    }
    let keyring = config
        .encryption
        .as_ref()
        .map(Keyring::from_config)
        .transpose()
        .map_err(|_| StartupError::Encryption)?
        .ok_or(StartupError::Encryption)?;
    let authority = authenticate(&repository, &config).await?;
    require_mounted_inventory(&repository, Some(&keyring)).await?;
    let metadata = match arguments.as_slice() {
        [action, source, destination] if action == "check-mounted" => {
            if !keyring.supports(source) || !keyring.supports(destination) {
                return Err(StartupError::KeyLifecycle(Failure::KeyUnavailable));
            }
            json!({"status": "mounted"})
        }
        [action, source, destination, reason] if action == "start" => {
            let id = repository
                .start_key_rotation(
                    authority,
                    source,
                    destination,
                    parse_reason(reason)?,
                    &keyring,
                )
                .await?;
            json!({"rotation_id": id})
        }
        [action, id, reason] if action == "resume" => {
            let id = repository
                .resume_key_rotation(authority, parse_id(id)?, parse_reason(reason)?)
                .await?;
            json!({"rotation_id": id})
        }
        [action, ids @ ..] if action == "status" && ids.len() <= 1 => {
            let id = ids.first().map(|id| parse_id(id)).transpose()?;
            let status = repository.key_rotation_status(authority, id).await?;
            json!({
                "rotation_id": status.id,
                "actor": status.actor,
                "correlation_id": status.correlation,
                "source_version": status.source,
                "destination_version": status.destination,
                "state": status.state,
                "envelopes_rotated": status.envelopes_rotated,
                "error_code": status.error_code,
                "live_verified_at": status.live_verified_at,
                "retired_at": status.retired_at,
            })
        }
        [action, id, kind, proof, covered_through, reason] if action == "retire" => {
            let kind = match kind.as_str() {
                "aged_out" => BackupEvidenceKind::AgedOut,
                "separate_recovery" => BackupEvidenceKind::SeparateRecovery,
                _ => return Err(StartupError::InvalidCommand),
            };
            let evidence = BackupEvidence {
                evidence_id: parse_id(proof)?,
                kind,
                covered_through: UtcTimestamp::from_offset_datetime(
                    OffsetDateTime::parse(covered_through, &Rfc3339)
                        .map_err(|_| StartupError::InvalidCommand)?,
                )
                .map_err(|_| StartupError::InvalidCommand)?,
            };
            let id = parse_id(id)?;
            repository
                .retire_credential_key(authority, id, evidence, parse_reason(reason)?)
                .await?;
            json!({"rotation_id": id, "state": "retired"})
        }
        _ => return Err(StartupError::InvalidCommand),
    };
    println!("{metadata}");
    Ok(())
}

fn parse_id<T: std::str::FromStr>(value: &str) -> Result<T, StartupError> {
    value.parse().map_err(|_| StartupError::InvalidCommand)
}

fn parse_reason(value: &str) -> Result<RotationReason, StartupError> {
    match value {
        "scheduled_rotation" => Ok(RotationReason::ScheduledRotation),
        "suspected_exposure" => Ok(RotationReason::SuspectedExposure),
        "key_age" => Ok(RotationReason::KeyAge),
        _ => Err(StartupError::InvalidCommand),
    }
}

async fn authenticate(
    repository: &PostgresPersistence,
    config: &ManagerConfig,
) -> Result<KeyLifecycleAuthority, Failure> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Err(Failure::Forbidden);
    }
    let mut input = Zeroizing::new(String::new());
    stdin
        .lock()
        .take(46)
        .read_to_string(&mut input)
        .map_err(|_| Failure::Forbidden)?;
    let token = input.strip_suffix('\n').unwrap_or(&input);
    let token = token.strip_suffix('\r').unwrap_or(token);
    let secret = decode_cookie_secret(token).map_err(|_| Failure::Forbidden)?;
    let verifier = SessionVerifierHash::new(hash_secret(b"human-session", secret.expose()));
    drop(secret);
    drop(input);
    let session =
        repository
            .authenticate_and_renew(verifier)
            .await
            .map_err(|error| match error {
                linex_application::SessionFailure::Invalid => Failure::Forbidden,
                _ => Failure::Unavailable,
            })?;
    let context = AuthenticatedUserContext::from_authenticated_session(
        session.user_id,
        CorrelationId::generate(),
    );
    let identity = repository
        .get_current(context)
        .await
        .map_err(|_| Failure::Unavailable)?;
    KeyLifecycleAuthority::authorize(
        context,
        &identity,
        &config.platform_admin_github_ids.iter().copied().collect(),
    )
}

pub(super) async fn run(
    repository: Arc<PostgresPersistence>,
    keyring: Arc<Keyring>,
    allowlist: BTreeSet<i64>,
    mut stop: watch::Receiver<bool>,
) {
    let mut tick = time::interval(Duration::from_millis(500));
    tick.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            biased;
            _ = stop.changed() => return,
            _ = tick.tick() => {}
        }
        // Cancelling the call drops its in-progress transaction and row fence.
        let result = tokio::select! {
            biased;
            _ = stop.changed() => return,
            result = time::timeout(Duration::from_secs(5), work(&repository, &keyring, &allowlist)) => result,
        };
        if let Ok(Err(error)) = result {
            tracing::warn!(target: "linex_manager", error_code = %error, "credential_rotation_retry");
        }
    }
}

async fn work(
    repository: &PostgresPersistence,
    keyring: &Keyring,
    allowlist: &BTreeSet<i64>,
) -> Result<(), Failure> {
    let Some(dispatch) = repository.next_key_rotation().await? else {
        return Ok(());
    };
    let github_id = GitHubUserId::new(dispatch.github_user_id).map_err(|_| Failure::Unavailable)?;
    let authority = KeyLifecycleAuthority::reauthorize(
        dispatch.actor,
        github_id,
        dispatch.correlation,
        allowlist,
    );
    let result = match authority {
        Ok(authority) => {
            repository
                .advance_key_rotation(authority, dispatch.id, keyring)
                .await
        }
        Err(error) => Err(error),
    };
    match result {
        Ok(_) => Ok(()),
        Err(Failure::Forbidden) => repository.reject_key_rotation(dispatch).await,
        Err(error) => Err(error),
    }
}
