use crate::{
    BoxFuture, ProtocolSecret,
    codex_credentials::{ApiKey, ChatGptAccount, CredentialCheck, DeviceCode},
    connections::ConnectionHealth,
};
use linex_domain::ConnectionOperationId;

/// All calls are admitted by the credential service. A device process lives
/// only on the replica holding its attempt lease and is canceled on drop.
pub trait CodexAuthProvider: Send + Sync {
    fn check_api_key<'a>(&'a self, key: &'a ApiKey) -> BoxFuture<'a, ConnectionHealth>;
    fn check_chatgpt<'a>(&'a self, bundle: &'a ProtocolSecret) -> BoxFuture<'a, CredentialCheck>;
    fn begin_device_login(
        &self,
        attempt: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<StartedDeviceLogin, ConnectionHealth>>;
}

/// Checks the deployment-pinned managed cache locally. Implementations
/// must neither make network calls nor expose either credential.
pub trait CodexRefreshValidator: Send + Sync {
    fn same_account(&self, current: &ProtocolSecret, candidate: &ProtocolSecret) -> bool;
}

pub struct StartedDeviceLogin {
    pub code: DeviceCode,
    pub process: Box<dyn CodexDeviceProcess>,
}

pub struct CompletedDeviceLogin {
    pub account: ChatGptAccount,
    pub bundle: ProtocolSecret,
}

pub trait CodexDeviceProcess: Send {
    /// Success requires independently reading the authenticated account and
    /// removing the plaintext auth home before returning the in-memory bundle.
    fn finish(&mut self) -> BoxFuture<'_, Result<CompletedDeviceLogin, ConnectionHealth>>;
}
