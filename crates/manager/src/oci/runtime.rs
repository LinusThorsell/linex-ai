use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    os::unix::{
        ffi::OsStrExt,
        fs::{FileTypeExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use linex_application::secrets::oci::{OciFailure as Failure, RegistryCredential};
use linex_domain::secrets::RegistryRepository;
use reqwest::header::HeaderValue;
use tokio::{io::AsyncReadExt, process::Command};
use zeroize::Zeroizing;

const DOCKER_TIMEOUT: Duration = Duration::from_secs(90);

/// A file with no directory entry and no inherited descriptor. The original
/// descriptor is root-owned; the runtime only receives image content via stdin.
pub(super) fn unlinked_file(directory: &Path) -> Result<File, Failure> {
    let path = directory.join(format!(
        ".linex-oci-{}",
        linex_domain::DomainEventId::generate()
    ));
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|_| Failure::Unavailable)?;
    fs::remove_file(path).map_err(|_| Failure::CleanupUnverified)?;
    verify_unlinked(&file)?;
    Ok(file)
}

fn verify_unlinked(file: &File) -> Result<(), Failure> {
    let metadata = file.metadata().map_err(|_| Failure::CleanupUnverified)?;
    if metadata.uid() != 0 || metadata.mode() & 0o777 != 0o600 || metadata.nlink() != 0 {
        return Err(Failure::CleanupUnverified);
    }
    Ok(())
}

pub(super) struct DockerAuthorization {
    file: File,
}

impl DockerAuthorization {
    pub(super) fn create(
        target: &RegistryRepository,
        credential: &RegistryCredential,
    ) -> Result<Self, Failure> {
        let file = unlinked_file(Path::new("/dev/shm"))?;
        let mut authorization = Self { file };
        let (username, password) = credential.fields().ok_or(Failure::Denied)?;
        let clear = Zeroizing::new(format!("{username}:{password}"));
        let encoded = Zeroizing::new(STANDARD.encode(clear.as_bytes()));
        // Hostname and base64 use a restricted alphabet. No escaping is needed.
        write!(
            authorization.file,
            "{{\"auths\":{{\"{}\":{{\"auth\":\"{}\"}}}}}}",
            target.hostname(),
            encoded.as_str()
        )
        .map_err(|_| Failure::Unavailable)?;
        Ok(authorization)
    }

    pub(super) fn header(&mut self, hostname: &str) -> Result<HeaderValue, Failure> {
        self.file.rewind().map_err(|_| Failure::Unavailable)?;
        let mut encoded = Zeroizing::new(String::new());
        Read::by_ref(&mut self.file)
            .take(128 * 1024)
            .read_to_string(&mut encoded)
            .map_err(|_| Failure::Unavailable)?;
        let prefix = format!("{{\"auths\":{{\"{hostname}\":{{\"auth\":\"");
        let auth = encoded
            .strip_prefix(&prefix)
            .and_then(|value| value.strip_suffix("\"}}}"))
            .ok_or(Failure::Unavailable)?;
        super::registry::basic_encoded(auth)
    }

    pub(super) fn clear(&self) -> Result<(), Failure> {
        self.file
            .set_len(0)
            .map_err(|_| Failure::CleanupUnverified)?;
        verify_unlinked(&self.file)?;
        if self
            .file
            .metadata()
            .map_err(|_| Failure::CleanupUnverified)?
            .len()
            != 0
        {
            return Err(Failure::CleanupUnverified);
        }
        Ok(())
    }
}

impl Drop for DockerAuthorization {
    fn drop(&mut self) {
        // Cancellation also closes the only descriptor. The file was already
        // unlinked before any authorization bytes were written.
        let _ = self.file.set_len(0);
    }
}

/// Deployment-owned path to the execution's rootless daemon and pinned CLI.
/// The CLI runs as the daemon's unprivileged user with a cleared environment.
pub struct DockerRuntime {
    cli: PathBuf,
    socket: PathBuf,
    uid: u32,
    gid: u32,
}

impl DockerRuntime {
    /// # Errors
    /// Requires a trusted absolute CLI path and an agent-owned Unix socket.
    pub fn new(cli: &Path, socket: PathBuf, uid: u32, gid: u32) -> Result<Self, Failure> {
        if !cli.is_absolute() || !socket.is_absolute() || uid == 0 || gid == 0 {
            return Err(Failure::RuntimeUnavailable);
        }
        let cli = cli
            .canonicalize()
            .map_err(|_| Failure::RuntimeUnavailable)?;
        for path in cli.ancestors() {
            let metadata = fs::symlink_metadata(path).map_err(|_| Failure::RuntimeUnavailable)?;
            if metadata.uid() != 0 || metadata.mode() & 0o022 != 0 {
                return Err(Failure::RuntimeUnavailable);
            }
        }
        if !cli.is_file()
            || !socket.as_os_str().as_bytes().iter().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.')
            })
        {
            return Err(Failure::RuntimeUnavailable);
        }
        let runtime = Self {
            cli,
            socket,
            uid,
            gid,
        };
        runtime.verify_socket()?;
        Ok(runtime)
    }

    fn verify_socket(&self) -> Result<(), Failure> {
        let metadata =
            fs::symlink_metadata(&self.socket).map_err(|_| Failure::RuntimeUnavailable)?;
        if metadata.uid() != self.uid || !metadata.file_type().is_socket() {
            return Err(Failure::RuntimeUnavailable);
        }
        Ok(())
    }

    fn command(&self) -> Result<Command, Failure> {
        self.verify_socket()?;
        let mut command = Command::new(&self.cli);
        command
            .env_clear()
            .current_dir("/")
            .args(["--config", "/nonexistent", "--host"])
            .arg(format!("unix://{}", self.socket.display()))
            .uid(self.uid)
            .gid(self.gid)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        Ok(command)
    }

    async fn read_metadata(&self, arguments: &[&str]) -> Result<Vec<u8>, Failure> {
        let mut process = self
            .command()?
            .args(arguments)
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|_| Failure::RuntimeUnavailable)?;
        let stdout = process.stdout.take().ok_or(Failure::RuntimeUnavailable)?;
        let mut bytes = Vec::new();
        stdout
            .take(4097)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| Failure::RuntimeUnavailable)?;
        if bytes.len() > 4096
            || !process
                .wait()
                .await
                .map_err(|_| Failure::RuntimeUnavailable)?
                .success()
        {
            return Err(Failure::RuntimeUnavailable);
        }
        Ok(bytes)
    }

    pub(super) async fn load(
        &self,
        image_archive: File,
        lookup: &str,
        expected_image_id: &str,
    ) -> Result<(), Failure> {
        tokio::time::timeout(DOCKER_TIMEOUT, async {
            let metadata = self
                .read_metadata(&["info", "--format", "{{json .SecurityOptions}}"])
                .await?;
            let security_options: Vec<&str> =
                serde_json::from_slice(&metadata).map_err(|_| Failure::RuntimeUnavailable)?;
            if !security_options.contains(&"name=rootless") {
                return Err(Failure::RuntimeUnavailable);
            }
            let result = self
                .command()?
                .args(["image", "load", "--quiet"])
                .stdin(Stdio::from(image_archive))
                .status()
                .await
                .map_err(|_| Failure::RuntimeUnavailable)?;
            if !result.success() {
                return Err(Failure::RuntimeUnavailable);
            }
            let bytes = self
                .read_metadata(&["image", "inspect", "--format", "{{.Id}}", "--", lookup])
                .await?;
            if bytes.strip_suffix(b"\n") != Some(expected_image_id.as_bytes()) {
                return Err(Failure::RuntimeUnavailable);
            }
            Ok(())
        })
        .await
        .map_err(|_| Failure::Timeout)?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_authorization_truncation_requires_worker_disposal() {
        let authorization = DockerAuthorization {
            file: File::open("/dev/null").unwrap(),
        };
        let failure = authorization.clear().unwrap_err();
        assert_eq!(failure, Failure::CleanupUnverified);
        assert!(failure.requires_worker_disposal());
    }
}
