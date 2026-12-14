use std::{
    fs::{self, DirBuilder, File},
    io::Read,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime},
};

use linex_application::{
    BoxFuture, ProtocolSecret,
    codex_credentials::{
        ChatGptAccount, CredentialCheck, DeviceCode, MAX_AUTH_BUNDLE_BYTES,
        execution::RateObservation,
    },
    connections::ConnectionHealth as Health,
    ports::providers::{CodexDeviceProcess, CompletedDeviceLogin, StartedDeviceLogin},
};
use linex_domain::{ConnectionOperationId, UtcTimestamp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};
use zeroize::Zeroizing;

use super::{CodexExecutable, DEVICE_URL};

const IO_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_FRAME: u64 = 256 * 1024;
const MAX_UNRELATED_MESSAGES: usize = 128;

fn io_error(_: std::io::Error) -> Health {
    Health::Unavailable
}

struct AuthHome {
    path: PathBuf,
    _lock: File,
}

impl AuthHome {
    fn create(root: &Path, id: ConnectionOperationId) -> Result<Self, Health> {
        let root_meta = fs::symlink_metadata(root).map_err(io_error)?;
        if !root_meta.is_dir() || root_meta.mode() & 0o777 != 0o700 {
            return Err(Health::Unavailable);
        }
        let path = root.join(id.to_string());
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(io_error)?;
        let result = (|| {
            let lock = File::open(&path).map_err(io_error)?;
            if root_meta.uid() != lock.metadata().map_err(io_error)?.uid() {
                return Err(Health::Unavailable);
            }
            lock.try_lock().map_err(|_| Health::Unavailable)?;
            Ok(Self {
                path: path.clone(),
                _lock: lock,
            })
        })();
        if result.is_err() {
            let _ = fs::remove_dir(&path);
        }
        result
    }

    fn auth_path(&self) -> PathBuf {
        self.path.join("auth.json")
    }

    fn read_bundle(&self) -> Result<ProtocolSecret, Health> {
        let path = self.auth_path();
        let metadata = fs::symlink_metadata(&path).map_err(io_error)?;
        if !metadata.is_file()
            || metadata.nlink() != 1
            || metadata.mode() & 0o077 != 0
            || !(1..=MAX_AUTH_BUNDLE_BYTES as u64).contains(&metadata.len())
        {
            return Err(Health::InvalidResponse);
        }
        let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_AUTH_BUNDLE_BYTES + 1));
        File::open(path)
            .map_err(io_error)?
            .take((MAX_AUTH_BUNDLE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
        if !(1..=MAX_AUTH_BUNDLE_BYTES).contains(&bytes.len()) {
            return Err(Health::InvalidResponse);
        }
        Ok(ProtocolSecret::new(std::mem::take(&mut *bytes)))
    }

    fn remove(&self) -> Result<(), Health> {
        match fs::remove_dir_all(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(error)),
        }
    }
}

impl Drop for AuthHome {
    fn drop(&mut self) {
        let _ = self.remove();
    }
}

/// A surviving process never opens an orphaned bundle. The attempt UUID is
/// just a local directory name. Only an unlocked directory owned by this
/// private auth root can be removed.
pub(super) fn sweep_orphan_homes(root: &Path) {
    if !fs::symlink_metadata(root).is_ok_and(|meta| meta.is_dir() && meta.mode() & 0o777 == 0o700) {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.take(512).flatten() {
        let Ok(id) = entry.file_name().into_string() else {
            continue;
        };
        if id.parse::<ConnectionOperationId>().is_err() {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_dir() {
            continue;
        }
        let path = entry.path();
        let Ok(file) = File::open(&path) else {
            continue;
        };
        let old_enough = file
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_some_and(|age| age >= Duration::from_secs(30));
        if old_enough && file.try_lock().is_ok() {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

fn command(executable: &CodexExecutable, home: &AuthHome) -> Command {
    let mut command = Command::new(&executable.path);
    command
        .env_clear()
        .env("HOME", &home.path)
        .env("CODEX_HOME", &home.path)
        .env("XDG_CONFIG_HOME", home.path.join("config"))
        .env("XDG_CACHE_HOME", home.path.join("cache"))
        .env("XDG_DATA_HOME", home.path.join("data"))
        .env("TMPDIR", &home.path)
        .env("RUST_LOG", "off")
        .current_dir(&home.path)
        .stderr(Stdio::null())
        .kill_on_drop(true);
    command
}

async fn verify_version(executable: &CodexExecutable, home: &AuthHome) -> Result<(), Health> {
    let mut child = command(executable, home)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(io_error)?;
    let stdout = child.stdout.take().ok_or(Health::Unavailable)?;
    let mut version = Vec::new();
    stdout
        .take(128)
        .read_to_end(&mut version)
        .await
        .map_err(io_error)?;
    let status = child.wait().await.map_err(io_error)?;
    let expected = format!("codex-cli {}", executable.version);
    if !status.success() || std::str::from_utf8(&version).map(str::trim).ok() != Some(&expected) {
        return Err(Health::Unavailable);
    }
    Ok(())
}

struct AppServer {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    home: AuthHome,
}

impl AppServer {
    async fn start(
        executable: &CodexExecutable,
        home: AuthHome,
        access_only: bool,
    ) -> Result<Self, Health> {
        verify_version(executable, &home).await?;
        let mut child = command(executable, &home)
            .args([
                "-c",
                "cli_auth_credentials_store=\"file\"",
                "-c",
                "forced_login_method=\"chatgpt\"",
                "app-server",
                "--listen",
                "stdio://",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(io_error)?;
        let input = child.stdin.take().ok_or(Health::Unavailable)?;
        let output = BufReader::new(child.stdout.take().ok_or(Health::Unavailable)?);
        let mut server = Self {
            child,
            input,
            output,
            home,
        };
        server.call(1, "initialize", json!({
            "clientInfo": {"name": "linex", "title": "Linex", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {"experimentalApi": access_only}
        })).await?;
        server.send(json!({"method": "initialized"})).await?;
        Ok(server)
    }

    async fn send(&mut self, value: impl Serialize + Send) -> Result<(), Health> {
        let mut request =
            Zeroizing::new(serde_json::to_vec(&value).map_err(|_| Health::InvalidResponse)?);
        drop(value);
        request.push(b'\n');
        self.input.write_all(&request).await.map_err(io_error)
    }

    async fn read(&mut self) -> Result<Value, Health> {
        let mut frame = Zeroizing::new(Vec::new());
        (&mut self.output)
            .take(MAX_FRAME)
            .read_until(b'\n', &mut frame)
            .await
            .map_err(io_error)?;
        if frame.is_empty() {
            return Err(Health::Unavailable);
        }
        if frame.last() != Some(&b'\n') {
            return Err(Health::InvalidResponse);
        }
        serde_json::from_slice(&frame).map_err(|_| Health::InvalidResponse)
    }

    async fn call(
        &mut self,
        id: u64,
        method: &str,
        params: impl Serialize + Send,
    ) -> Result<Value, Health> {
        #[derive(Serialize)]
        struct Call<'a, T> {
            id: u64,
            method: &'a str,
            params: T,
        }
        self.send(Call { id, method, params }).await?;
        for _ in 0..MAX_UNRELATED_MESSAGES {
            let mut message = self.read().await?;
            match message.get("id").and_then(Value::as_u64) {
                Some(observed) if observed == id && message.get("method").is_none() => {
                    if let Some(error) = message.get("error") {
                        return Err(match error["code"].as_i64() {
                            Some(-32602) => Health::Denied,
                            Some(-32603) => Health::Unavailable,
                            _ => Health::InvalidResponse,
                        });
                    }
                    return message
                        .get_mut("result")
                        .map(Value::take)
                        .ok_or(Health::InvalidResponse);
                }
                None if message.get("id").is_none() && message.get("method").is_some() => {}
                _ => return Err(Health::InvalidResponse),
            }
        }
        Err(Health::InvalidResponse)
    }

    async fn wait_for_login(&mut self, login_id: &str) -> Result<(), Health> {
        for _ in 0..MAX_UNRELATED_MESSAGES {
            let message = self.read().await?;
            if message.get("id").is_some() {
                return Err(Health::InvalidResponse);
            }
            if message["method"] != "account/login/completed"
                || message["params"]["loginId"].as_str() != Some(login_id)
            {
                continue;
            }
            return match message["params"]["success"].as_bool() {
                Some(true) => Ok(()),
                Some(false) => Err(Health::Denied),
                None => Err(Health::InvalidResponse),
            };
        }
        Err(Health::InvalidResponse)
    }

    async fn account(&mut self) -> Result<ChatGptAccount, Health> {
        let account = self
            .call(3, "account/read", json!({"refreshToken": false}))
            .await?;
        account_metadata(&account)
    }

    async fn stop(&mut self) -> Result<(), Health> {
        self.child.kill().await.map_err(io_error)
    }
}

fn account_metadata(response: &Value) -> Result<ChatGptAccount, Health> {
    let account = &response["account"];
    if account["type"] != "chatgpt" || response["requiresOpenaiAuth"] != true {
        return Err(Health::Denied);
    }
    let email_initial = account["email"]
        .as_str()
        .filter(|value| {
            value.len() <= 254
                && value.is_ascii()
                && !value
                    .bytes()
                    .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
        })
        .and_then(|email| email.split_once('@'))
        .filter(|(local, domain)| {
            !local.is_empty() && domain.contains('.') && !domain.contains('@')
        })
        .and_then(|(local, _)| local.chars().next())
        .filter(char::is_ascii_alphanumeric);
    let user_initial = response["userId"]
        .as_str()
        .filter(|value| {
            (8..=128).contains(&value.len())
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
        .and_then(|id| id.chars().next())
        .filter(char::is_ascii_alphanumeric);
    let initial = email_initial
        .or(user_initial)
        .ok_or(Health::InvalidResponse)?;
    let plan = known_plan(account["planType"].as_str()).ok_or(Health::InvalidResponse)?;
    Ok(ChatGptAccount {
        masked_identity: format!("{initial}***"),
        plan,
    })
}

fn known_plan(plan: Option<&str>) -> Option<&'static str> {
    const PLANS: &[&str] = &[
        "free",
        "go",
        "plus",
        "pro",
        "prolite",
        "promax",
        "team",
        "self_serve_business_prolite",
        "self_serve_business_usage_based",
        "business",
        "ent26",
        "enterprise_cbp_automation",
        "enterprise_cbp_usage_based",
        "enterprise",
        "edu",
        "edu_plus",
        "edu_pro",
        "sci",
        "sci_plus",
    ];
    PLANS.iter().copied().find(|&known| Some(known) == plan)
}

struct DeviceProcess {
    server: AppServer,
    login_id: String,
}

impl CodexDeviceProcess for DeviceProcess {
    fn finish(&mut self) -> BoxFuture<'_, Result<CompletedDeviceLogin, Health>> {
        Box::pin(async move {
            self.server.wait_for_login(&self.login_id).await?;
            timeout(IO_TIMEOUT, async {
                let account = self.server.account().await?;
                self.server.stop().await?;
                let bundle = self.server.home.read_bundle()?;
                self.server.home.remove()?;
                Ok(CompletedDeviceLogin { account, bundle })
            })
            .await
            .map_err(|_| Health::Unavailable)?
        })
    }
}

pub(super) async fn device_login(
    executable: &CodexExecutable,
    attempt: ConnectionOperationId,
) -> Result<StartedDeviceLogin, Health> {
    timeout(IO_TIMEOUT, async {
        let home = AuthHome::create(&executable.auth_directory, attempt)?;
        sweep_orphan_homes(&executable.auth_directory);
        let mut server = AppServer::start(executable, home, false).await?;
        let mut response = server
            .call(
                2,
                "account/login/start",
                json!({"type": "chatgptDeviceCode"}),
            )
            .await?;
        if response["type"] != "chatgptDeviceCode" || response["verificationUrl"] != DEVICE_URL {
            return Err(Health::InvalidResponse);
        }
        let login_id = response["loginId"]
            .as_str()
            .filter(|id| id.len() == 36 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
            .ok_or(Health::InvalidResponse)?
            .to_owned();
        let Some(Value::String(code)) = response.get_mut("userCode").map(Value::take) else {
            return Err(Health::InvalidResponse);
        };
        let code = DeviceCode::new(ProtocolSecret::new(code.into_bytes()))?;
        Ok(StartedDeviceLogin {
            code,
            process: Box::new(DeviceProcess { server, login_id }),
        })
    })
    .await
    .map_err(|_| Health::Unavailable)?
}

pub(super) async fn check_saved_login(
    executable: &CodexExecutable,
    bundle: &ProtocolSecret,
) -> CredentialCheck {
    let outcome = timeout(IO_TIMEOUT, async {
        let access = saved_access(bundle)?;
        let home = AuthHome::create(
            &executable.auth_directory,
            ConnectionOperationId::generate(),
        )?;
        sweep_orphan_homes(&executable.auth_directory);
        let mut server = AppServer::start(executable, home, true).await?;
        let result = server.check_access(access).await;
        server.stop().await?;
        server.home.remove()?;
        result
    })
    .await;
    match outcome {
        Ok(Ok(rate)) => CredentialCheck {
            health: if rate.limited == Some(true) {
                Health::RateLimited
            } else {
                Health::Healthy
            },
            rate,
        },
        Ok(Err(failure)) => failure.into(),
        Err(_) => Health::Unavailable.into(),
    }
}

#[derive(Deserialize)]
struct SavedAccess<'a> {
    #[serde(borrow)]
    tokens: Access<'a>,
}

#[derive(Deserialize)]
struct Access<'a> {
    access_token: &'a str,
    account_id: &'a str,
}

fn saved_access(bundle: &ProtocolSecret) -> Result<Access<'_>, Health> {
    let saved: SavedAccess<'_> =
        serde_json::from_slice(bundle.expose()).map_err(|_| Health::InvalidResponse)?;
    let access = saved.tokens;
    if access.access_token.is_empty()
        || access.access_token.len() > 32 * 1024
        || !access.access_token.bytes().all(|b| b.is_ascii_graphic())
        || access.account_id.is_empty()
        || access.account_id.len() > 128
        || !access
            .account_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return Err(Health::InvalidResponse);
    }
    Ok(access)
}

pub(super) fn same_saved_account(current: &ProtocolSecret, candidate: &ProtocolSecret) -> bool {
    match (saved_access(current), saved_access(candidate)) {
        (Ok(previous), Ok(refreshed)) => previous.account_id == refreshed.account_id,
        _ => false,
    }
}

impl AppServer {
    /// Validate the stored access grant without giving the subprocess a refresh
    /// token. Managed Codex auth can refresh proactively even on a read.
    async fn check_access(&mut self, access: Access<'_>) -> Result<RateObservation, Health> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct ExternalLogin<'a> {
            #[serde(rename = "type")]
            kind: &'static str,
            access_token: &'a str,
            chatgpt_account_id: &'a str,
        }
        let login = ExternalLogin {
            kind: "chatgptAuthTokens",
            access_token: access.access_token,
            chatgpt_account_id: access.account_id,
        };
        let result = self.call(2, "account/login/start", login).await?;
        if result["type"] != "chatgptAuthTokens" {
            return Err(Health::InvalidResponse);
        }
        let result = self
            .call(
                3,
                "account/rateLimits/read",
                json!({"excludeResetCreditDetails": true}),
            )
            .await?;
        rate_observation(&result["rateLimits"])
    }
}

// 0.174.0 publishes a primary and secondary window on the default Codex
// bucket. Keep the highest utilization and the latest reset of any
// exhausted window. A missing reset on a blocking window stays unknown.
fn rate_observation(snapshot: &Value) -> Result<RateObservation, Health> {
    let snapshot = snapshot.as_object().ok_or(Health::InvalidResponse)?;
    let windows = ["primary", "secondary"]
        .into_iter()
        .filter_map(|kind| {
            let window = snapshot.get(kind)?.as_object()?;
            let used = window.get("usedPercent")?.as_u64()?;
            let reset = window
                .get("resetsAt")
                .and_then(Value::as_i64)
                .and_then(|seconds| time::OffsetDateTime::from_unix_timestamp(seconds).ok())
                .and_then(|time| UtcTimestamp::from_offset_datetime(time).ok());
            Some((used, reset))
        })
        .collect::<Vec<_>>();
    let used = windows.iter().map(|(used, _)| *used).max();
    let reached = snapshot
        .get("rateLimitReachedType")
        .filter(|kind| !kind.is_null());
    let limited = reached.is_some() || used.is_some_and(|used| used >= 100);
    let resets_at = if reached.is_some_and(|kind| kind != "rate_limit_reached") {
        // Workspace credits and spend controls have distinct recovery rules.
        None
    } else if limited {
        windows
            .iter()
            .filter(|(used, _)| *used >= 100)
            .map(|(_, reset)| *reset)
            .try_fold(None, |latest, reset| {
                reset.map(|reset| latest.max(Some(reset)))
            })
            .flatten()
    } else {
        windows.iter().filter_map(|(_, reset)| *reset).min()
    };
    Ok(RateObservation {
        used_percent: used.and_then(|used| u8::try_from(used.min(100)).ok()),
        resets_at,
        limited: if limited {
            Some(true)
        } else {
            used.map(|_| false)
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn codex_0174_rate_windows_keep_unknown_resets_and_choose_the_blocking_window() {
        let limits = rate_observation(&json!({
            "primary": {"usedPercent": 100, "resetsAt": 1_730_947_200},
            "secondary": {"usedPercent": 25, "resetsAt": 1_730_948_200}
        }))
        .unwrap();
        assert_eq!(limits.limited, Some(true));
        assert_eq!(limits.used_percent, Some(100));
        assert_eq!(
            limits
                .resets_at
                .unwrap()
                .as_offset_datetime()
                .unix_timestamp(),
            1_730_947_200
        );
        let incomplete = rate_observation(&json!({
            "primary": {"usedPercent": 100, "resetsAt": 1_730_947_200},
            "secondary": {"usedPercent": 100, "resetsAt": null}
        }))
        .unwrap();
        assert_eq!(incomplete.limited, Some(true));
        assert_eq!(incomplete.resets_at, None);
        let credits = rate_observation(&json!({
            "rateLimitReachedType": "workspace_owner_credits_depleted",
            "primary": {"usedPercent": 100, "resetsAt": 1_730_947_200}
        }))
        .unwrap();
        assert_eq!(credits.limited, Some(true));
        assert_eq!(credits.resets_at, None);
        assert_eq!(
            rate_observation(&json!({})).unwrap(),
            RateObservation::default()
        );
        assert_eq!(
            rate_observation(&json!("synthetic-provider-echo")),
            Err(Health::InvalidResponse)
        );
    }

    #[test]
    fn codex_refresh_requires_a_valid_cache_for_the_same_account() {
        let bundle = |account: &str| {
            ProtocolSecret::new(
                serde_json::to_vec(&json!({"tokens":{
                    "access_token":"synthetic-safe-codex-access", "account_id":account
                }}))
                .unwrap(),
            )
        };
        let original = bundle("original-account");
        assert!(same_saved_account(&original, &bundle("original-account")));
        assert!(!same_saved_account(&original, &bundle("another-account")));
        assert!(!same_saved_account(
            &original,
            &ProtocolSecret::new(b"{}".to_vec())
        ));
    }

    struct Fixture {
        root: PathBuf,
        executable: CodexExecutable,
    }

    impl Fixture {
        fn new(mode: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "linex-codex-test-{}",
                ConnectionOperationId::generate()
            ));
            DirBuilder::new().mode(0o700).create(&root).unwrap();
            let auth_directory = root.join("auth");
            DirBuilder::new()
                .mode(0o700)
                .create(&auth_directory)
                .unwrap();
            let path = root.join("codex");
            let script = format!("#!/bin/sh\nmode={mode}\n{PROTOCOL}");
            fs::write(&path, script).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            Self {
                root,
                executable: CodexExecutable {
                    path,
                    version: "0.174.0".into(),
                    auth_directory,
                },
            }
        }

        fn empty(&self) -> bool {
            fs::read_dir(&self.executable.auth_directory)
                .unwrap()
                .next()
                .is_none()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    const BUNDLE: &[u8] = br#"{"tokens":{"access_token":"synthetic-app-server-access","account_id":"fixture-account","refresh_token":"synthetic-do-not-forward"}}"#;
    const PROTOCOL: &str = r#"
[ "$HOME" = "$CODEX_HOME" ] && [ -z "${OPENAI_API_KEY+x}" ] && [ -z "${LINEX_DATABASE_URL+x}" ] || exit 7
if [ "$1" = "--version" ]; then printf '%s\n' 'codex-cli 0.174.0'; exit; fi
id='4a370b98-5cf3-4451-b4e9-2fd36e594881'
while IFS= read -r line; do
  case "$line" in
    *'"method":"initialize"'*) printf '%s\n' '{"id":1,"result":{}}' ;;
    *'"method":"account/login/start"'*)
      case "$line" in
        *'synthetic-do-not-forward'*) exit 7 ;;
        *'"type":"chatgptAuthTokens"'*'"accessToken":"synthetic-app-server-access"'*'"chatgptAccountId":"fixture-account"'*)
          [ ! -e "$CODEX_HOME/auth.json" ] || exit 7
          printf '%s\n' '{"id":2,"result":{"type":"chatgptAuthTokens"}}'
          continue
          ;;
      esac
      url='https://auth.openai.com/codex/device'
      if [ "$mode" = bad_url ]; then url='https://invalid.example/codex/device'; fi
      printf '{"id":2,"result":{"type":"chatgptDeviceCode","loginId":"%s","verificationUrl":"%s","userCode":"DEMO-4312"}}\n' "$id" "$url"
      umask 077
      printf '%s' '{"tokens":{"access_token":"synthetic-app-server-access","account_id":"fixture-account","refresh_token":"synthetic-do-not-forward"}}' > "$CODEX_HOME/auth.json"
      printf '%s\n' '{"method":"account/login/completed","params":{"loginId":"different","success":false,"error":"synthetic-provider-error"}}'
      printf '{"method":"account/login/completed","params":{"loginId":"%s","success":true}}\n' "$id"
      ;;
    *'"method":"account/rateLimits/read"'*)
      printf '%s\n' '{"id":3,"result":{"rateLimits":{}}}'
      ;;
    *'"method":"account/read"'*)
      [ -s "$CODEX_HOME/auth.json" ] || exit 8
      if [ "$mode" = invalid_identity ]; then
        printf '%s\n' '{"id":3,"result":{"account":{"type":"apiKey"},"requiresOpenaiAuth":true}}'
      else
        printf '%s\n' '{"id":3,"result":{"account":{"type":"chatgpt","email":"example-user@example.invalid","planType":"plus"},"requiresOpenaiAuth":true}}'
      fi
      ;;
  esac
done
"#;

    #[tokio::test]
    async fn codex_app_server_qualifies_matching_completion_and_cleans_auth_files() {
        let fixture = Fixture::new("valid");
        let mut login = device_login(&fixture.executable, ConnectionOperationId::generate())
            .await
            .unwrap();
        assert_eq!(login.code.secret().expose(), b"DEMO-4312");
        assert!(!format!("{:?}", login.code).contains("DEMO-4312"));
        let completed = login.process.finish().await.unwrap();
        assert_eq!(completed.account.masked_identity, "e***");
        assert_eq!(completed.account.plan, "plus");
        assert_eq!(completed.bundle.expose(), BUNDLE);
        assert!(fixture.empty());
        assert_eq!(
            check_saved_login(&fixture.executable, &completed.bundle)
                .await
                .health,
            Health::Healthy
        );
        assert!(fixture.empty());
    }

    #[tokio::test]
    async fn codex_app_server_rejects_host_substitution_and_invalid_identity() {
        let fixture = Fixture::new("bad_url");
        let result = device_login(&fixture.executable, ConnectionOperationId::generate()).await;
        assert!(matches!(result, Err(Health::InvalidResponse)));
        assert!(fixture.empty());
        let fixture = Fixture::new("invalid_identity");
        let mut login = device_login(&fixture.executable, ConnectionOperationId::generate())
            .await
            .unwrap();
        assert!(matches!(login.process.finish().await, Err(Health::Denied)));
        drop(login);
        assert!(fixture.empty());
    }

    #[tokio::test]
    async fn codex_app_server_removes_files_when_attempt_is_abandoned() {
        let fixture = Fixture::new("valid");
        let attempt = ConnectionOperationId::generate();
        let login = device_login(&fixture.executable, attempt).await.unwrap();
        assert!(
            fixture
                .executable
                .auth_directory
                .join(attempt.to_string())
                .is_dir()
        );
        drop(login);
        assert!(fixture.empty());
    }

    #[test]
    fn codex_orphan_cleanup_preserves_live_auth_homes_and_removes_unlocked_material() {
        let fixture = Fixture::new("valid");
        let active = AuthHome::create(
            &fixture.executable.auth_directory,
            ConnectionOperationId::generate(),
        )
        .unwrap();
        let orphan = fixture
            .executable
            .auth_directory
            .join(ConnectionOperationId::generate().to_string());
        DirBuilder::new().mode(0o700).create(&orphan).unwrap();
        fs::write(orphan.join("auth.json"), BUNDLE).unwrap();
        let age = SystemTime::now() - Duration::from_secs(60);
        for path in [&active.path, &orphan] {
            File::open(path)
                .unwrap()
                .set_times(fs::FileTimes::new().set_modified(age))
                .unwrap();
        }
        sweep_orphan_homes(&fixture.executable.auth_directory);
        assert!(active.path.is_dir());
        assert!(!orphan.exists());
        drop(active);
        assert!(fixture.empty());
    }
}
