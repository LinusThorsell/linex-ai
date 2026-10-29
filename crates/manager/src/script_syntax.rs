//! Trusted, bounded Bash parser adapter. Submitted programs are never run.
use linex_application::{
    BoxFuture,
    project_settings::{ScriptSyntaxValidator, SettingsFailure},
};
use std::{process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, process::Command, sync::Semaphore};

pub struct BashSyntaxValidator {
    slots: Semaphore,
    executable: std::path::PathBuf,
}
impl Default for BashSyntaxValidator {
    fn default() -> Self {
        let executable = std::env::var_os("PATH")
            .and_then(|path| {
                std::env::split_paths(&path)
                    .map(|directory| directory.join("bash"))
                    .find(|path| path.is_absolute() && path.is_file())
            })
            .unwrap_or_else(|| "/bin/bash".into());
        Self {
            slots: Semaphore::new(4),
            executable,
        }
    }
}
impl ScriptSyntaxValidator for BashSyntaxValidator {
    fn validate<'a>(
        &'a self,
        field: &'static str,
        script: &'a str,
    ) -> BoxFuture<'a, Result<(), SettingsFailure>> {
        Box::pin(async move {
            if script.len() > 64 * 1024 || script.contains('\0') {
                return Err(SettingsFailure::Syntax { field });
            }
            if script.is_empty() {
                return Ok(());
            }
            let validation = async {
                let _slot = self
                    .slots
                    .acquire()
                    .await
                    .map_err(|_| SettingsFailure::ValidatorUnavailable)?;
                let mut child = Command::new(&self.executable)
                    .args(["--noprofile", "--norc", "-n"])
                    .env_clear()
                    .env("LC_ALL", "C")
                    .env("PATH", "")
                    .current_dir("/")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(true)
                    .spawn()
                    .map_err(|_| SettingsFailure::ValidatorUnavailable)?;
                let mut input = child
                    .stdin
                    .take()
                    .ok_or(SettingsFailure::ValidatorUnavailable)?;
                // Broken pipe can be an early syntax rejection. Still wait for
                // the exit status; no script text or parser output is retained.
                let _ = input.write_all(script.as_bytes()).await;
                drop(input);
                let status = child
                    .wait()
                    .await
                    .map_err(|_| SettingsFailure::ValidatorUnavailable)?;
                if status.success() {
                    Ok(())
                } else {
                    Err(SettingsFailure::Syntax { field })
                }
            };
            tokio::time::timeout(Duration::from_secs(2), validation)
                .await
                .map_err(|_| SettingsFailure::ValidatorUnavailable)?
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn syntax_is_checked_without_any_execution_or_expansion() {
        let parser = BashSyntaxValidator::default();
        for script in [
            "",
            "set -euo pipefail\nprintf '%s' hello\n",
            "cat <<'END'\n$(bad)\nEND\n",
        ] {
            assert!(parser.validate("validation", script).await.is_ok());
        }
        for script in ["if then", "echo 'unterminated", "for x in; do", "x=$(echo"] {
            assert_eq!(
                parser.validate("validation", script).await,
                Err(SettingsFailure::Syntax {
                    field: "validation"
                })
            );
        }
        let marker = std::env::temp_dir().join(format!(
            "linex-syntax-{}",
            linex_domain::CorrelationId::generate()
        ));
        let scripts = [
            format!("touch '{}'", marker.display()),
            format!("echo $(touch '{}')", marker.display()),
            format!("echo `touch '{}'`", marker.display()),
            format!("cat <(touch '{}')", marker.display()),
            format!("cat <<END\n$(touch '{}')\nEND", marker.display()),
            format!("echo $((a[$(touch '{}')]))", marker.display()),
            format!("trap 'touch {}' EXIT", marker.display()),
            "exec bash -i; sleep 10000; exit 99".into(),
        ];
        for script in scripts {
            assert!(parser.validate("validation", &script).await.is_ok());
            assert!(!marker.exists());
        }
        assert_eq!(
            parser.validate("bootstrap", &"x".repeat(65537)).await,
            Err(SettingsFailure::Syntax { field: "bootstrap" })
        );
    }
}
