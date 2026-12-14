//! The Models API and the pinned Codex app-server auth transport.
mod app_server;

use std::{path::PathBuf, time::Duration};

use linex_application::{
    BoxFuture, ProtocolSecret,
    codex_credentials::{ApiKey, CredentialCheck},
    connections::ConnectionHealth as Health,
    ports::providers::{CodexAuthProvider, CodexRefreshValidator, StartedDeviceLogin},
};
use linex_domain::ConnectionOperationId;
use reqwest::{
    Client, Request, Response, StatusCode,
    header::{AUTHORIZATION, HeaderValue},
};
use serde::Deserialize;
use zeroize::Zeroizing;

pub const DEVICE_URL: &str = "https://auth.openai.com/codex/device";

#[derive(Clone, Debug)]
pub struct CodexExecutable {
    pub path: PathBuf,
    pub version: String,
    pub auth_directory: PathBuf,
}

pub struct AuthAdapter {
    http: Client,
    executable: Option<CodexExecutable>,
}

impl AuthAdapter {
    /// # Errors
    /// The fixed-origin HTTPS client could not be initialized.
    pub fn new(executable: Option<CodexExecutable>) -> Result<Self, Health> {
        let http = Client::builder()
            .https_only(true)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|_| Health::Unavailable)?;
        Ok(Self { http, executable })
    }

    pub fn start_directory_cleanup(&self, mut stopped: tokio::sync::watch::Receiver<bool>) {
        let Some(executable) = &self.executable else {
            return;
        };
        let directory = executable.auth_directory.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(30));
            loop {
                tokio::select! {
                    biased;
                    _ = stopped.changed() => break,
                    _ = tick.tick() => app_server::sweep_orphan_homes(&directory),
                }
            }
        });
    }

    async fn test_models(&self, key: &ApiKey) -> Health {
        let Ok(request) = self.models_request(key) else {
            return Health::InvalidResponse;
        };
        let Ok(response) = self.http.execute(request).await else {
            return Health::Unavailable;
        };
        match response.status() {
            StatusCode::OK => models_health(response).await,
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Health::Denied,
            StatusCode::TOO_MANY_REQUESTS => Health::RateLimited,
            status if status.is_server_error() => Health::Unavailable,
            _ => Health::InvalidResponse,
        }
    }

    fn models_request(&self, key: &ApiKey) -> Result<Request, Health> {
        let mut bearer = Zeroizing::new(Vec::from(b"Bearer ".as_slice()));
        bearer.extend_from_slice(key.secret().expose());
        let mut authorization =
            HeaderValue::from_bytes(&bearer).map_err(|_| Health::InvalidResponse)?;
        authorization.set_sensitive(true);
        self.http
            .get("https://api.openai.com/v1/models")
            .header(AUTHORIZATION, authorization)
            .build()
            .map_err(|_| Health::InvalidResponse)
    }
}

async fn models_health(mut response: Response) -> Health {
    const LIMIT: usize = 1024 * 1024;
    let mut body = Zeroizing::new(Vec::new());
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) if chunk.len() <= LIMIT - body.len() => body.extend_from_slice(&chunk),
            Ok(Some(_)) => return Health::InvalidResponse,
            Ok(None) => break,
            Err(_) => return Health::Unavailable,
        }
    }
    models_reply(&body)
}

fn models_reply(body: &[u8]) -> Health {
    #[derive(Deserialize)]
    struct Models<'a> {
        object: &'a str,
        #[serde(rename = "data")]
        _data: Vec<serde::de::IgnoredAny>,
    }
    match serde_json::from_slice::<Models<'_>>(body) {
        Ok(models) if models.object == "list" => Health::Healthy,
        _ => Health::InvalidResponse,
    }
}

impl CodexAuthProvider for AuthAdapter {
    fn check_api_key<'a>(&'a self, key: &'a ApiKey) -> BoxFuture<'a, Health> {
        Box::pin(self.test_models(key))
    }

    fn check_chatgpt<'a>(&'a self, bundle: &'a ProtocolSecret) -> BoxFuture<'a, CredentialCheck> {
        Box::pin(async move {
            let Some(executable) = &self.executable else {
                return Health::Unavailable.into();
            };
            app_server::check_saved_login(executable, bundle).await
        })
    }

    fn begin_device_login(
        &self,
        attempt: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<StartedDeviceLogin, Health>> {
        Box::pin(async move {
            let executable = self.executable.as_ref().ok_or(Health::Unavailable)?;
            app_server::device_login(executable, attempt).await
        })
    }
}

impl CodexRefreshValidator for AuthAdapter {
    fn same_account(&self, current: &ProtocolSecret, candidate: &ProtocolSecret) -> bool {
        app_server::same_saved_account(current, candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_api_key_check_uses_fixed_tls_origin_and_safe_read_response() {
        let raw = "synthetic-fixed-origin-codex-X3K1";
        let key = ApiKey::new(ProtocolSecret::new(raw.as_bytes().to_vec())).unwrap();
        let adapter = AuthAdapter::new(None).unwrap();
        let request = adapter.models_request(&key).unwrap();
        assert_eq!(request.method(), reqwest::Method::GET);
        assert_eq!(request.url().as_str(), "https://api.openai.com/v1/models");
        assert!(request.body().is_none());
        assert!(request.headers()[AUTHORIZATION].is_sensitive());
        assert!(!format!("{request:?}").contains(raw));
        assert_eq!(
            models_reply(br#"{"object":"list","data":[]}"#),
            Health::Healthy
        );
        assert_eq!(
            models_reply(br#"{"object":"list","data":"bad"}"#),
            Health::InvalidResponse
        );
        assert_eq!(
            models_reply(b"<html>not an API response</html>"),
            Health::InvalidResponse
        );
    }
}
