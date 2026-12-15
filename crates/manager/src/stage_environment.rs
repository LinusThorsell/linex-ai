//! Trusted Supervisor stage handoff. No Manager HTTP route calls this adapter.
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    os::unix::process::CommandExt as _,
    path::Path,
    process::{ExitStatus, Stdio},
    time::Duration,
};

use linex_application::{
    codex_credentials::execution::ExecutionCredentialScope,
    secrets::{
        SecretUseFailure,
        environment::{EnvironmentBinding, EnvironmentStageAdmission, EnvironmentWorkerProofs},
    },
};
use linex_domain::{SecretVersionId, project_settings::EnvironmentStage};
use tokio::{
    io::{AsyncRead, AsyncReadExt as _},
    process::{Child, Command},
};
use zeroize::{Zeroize, Zeroizing};

mod redaction;
use redaction::{MAX_TEXT_BYTES, Redactor};
pub use redaction::{OutputSuppressed, RedactedText};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StageSetupFailure {
    AssignmentUnavailable,
    SecretUnavailable,
    AdmissionUnavailable,
    Unsupported,
    RedactionUnavailable,
    StartFailed,
}

impl From<SecretUseFailure> for StageSetupFailure {
    fn from(failure: SecretUseFailure) -> Self {
        match failure {
            SecretUseFailure::AssignmentUnavailable => Self::AssignmentUnavailable,
            SecretUseFailure::SecretUnavailable => Self::SecretUnavailable,
            SecretUseFailure::Unavailable => Self::AdmissionUnavailable,
        }
    }
}

impl StageSetupFailure {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::AssignmentUnavailable => "assignment_unavailable",
            Self::SecretUnavailable => "secret_unavailable",
            Self::AdmissionUnavailable => "unavailable",
            Self::Unsupported => "stage_setup_unsupported",
            Self::RedactionUnavailable => "stage_redaction_unavailable",
            Self::StartFailed => "stage_start_failed",
        }
    }

    /// Safe setup feedback. Raw OS errors, command details and input are discarded.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::AssignmentUnavailable => "The execution assignment is no longer available.",
            Self::SecretUnavailable => {
                "Review the project's approved secret grants and pinned versions."
            }
            Self::AdmissionUnavailable => {
                "The stage's environment admission is temporarily unavailable."
            }
            Self::Unsupported => {
                "Use a supported stage launcher and configure required values as project environment bindings."
            }
            Self::RedactionUnavailable => {
                "The stage's secret redaction limit was exceeded. Review the configured environment values."
            }
            Self::StartFailed => {
                "The stage process could not start. Check its executable, workspace and environment size."
            }
        }
    }
}

/// Supplied by trusted Supervisor configuration and lifecycle code. Resolve
/// program and working directory independently of admitted values.
pub struct StageCommand<'a> {
    pub stage: EnvironmentStage,
    pub program: &'a Path,
    pub current_dir: &'a Path,
    pub args: &'a [&'a OsStr],
    pub approved_environment: &'a BTreeMap<OsString, OsString>,
}

impl StageCommand<'_> {
    fn command(&self, agent: StageAgent) -> Result<Command, StageSetupFailure> {
        if !self.program.is_absolute() || !self.current_dir.is_absolute() {
            return Err(StageSetupFailure::Unsupported);
        }
        let mut command = std::process::Command::new(self.program);
        command
            .uid(agent.uid)
            .gid(agent.gid)
            .current_dir(self.current_dir)
            .env_clear()
            .envs(self.approved_environment)
            .args(self.args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut command = Command::from(command);
        command.kill_on_drop(true);
        Ok(command)
    }
}

/// M6.3 provisions this unprivileged identity.
#[derive(Clone, Copy)]
pub struct StageAgent {
    uid: u32,
    gid: u32,
}

impl StageAgent {
    /// # Errors
    /// The Supervisor must never launch a stage with root UID or GID.
    pub const fn new(uid: u32, gid: u32) -> Result<Self, StageSetupFailure> {
        if uid == 0 || gid == 0 {
            return Err(StageSetupFailure::Unsupported);
        }
        Ok(Self { uid, gid })
    }
}

/// Supervisor-owned state, destroyed with the execution. Previous stages'
/// values stay protected in later output but are never reused for admission.
pub struct StageEnvironment {
    scope: ExecutionCredentialScope,
    agent: StageAgent,
    redactor: Redactor,
}

impl StageEnvironment {
    #[must_use]
    pub fn new(scope: ExecutionCredentialScope, agent: StageAgent) -> Self {
        Self {
            scope,
            agent,
            redactor: Redactor::default(),
        }
    }

    /// Freshly admit and spawn one stage. Awaiting admission is the last I/O
    /// before spawn. The OS result is separate from the Manager admission audit.
    ///
    /// # Errors
    /// Invalid launch configuration, denied admission, insufficient redaction
    /// capacity or an OS spawn failure prevents a launch receipt.
    pub async fn start<'a>(
        &'a mut self,
        admission: &dyn EnvironmentStageAdmission,
        proofs: EnvironmentWorkerProofs<'_>,
        request: StageCommand<'_>,
    ) -> Result<StartedStage<'a>, StageSetupFailure> {
        let mut command = request.command(self.agent)?;
        let (assignment, stage, bindings) = admission
            .admit_stage(proofs, request.stage)
            .await?
            .into_parts();
        let local_scope = ExecutionCredentialScope {
            correlation: self.scope.correlation,
            ..assignment
        };
        if local_scope != self.scope || stage != request.stage {
            return Err(StageSetupFailure::AssignmentUnavailable);
        }
        self.redactor
            .register(&bindings)
            .map_err(|_| StageSetupFailure::RedactionUnavailable)?;
        let versions = bindings.iter().map(EnvironmentBinding::version).collect();
        for binding in &bindings {
            command.env(binding.name(), binding.value());
        }
        let child = command
            .spawn()
            .map_err(|_| StageSetupFailure::StartFailed)?;
        Ok(StartedStage {
            child,
            launch: StageLaunch {
                assignment,
                stage,
                versions,
            },
            redactor: &self.redactor,
        })
    }

    /// Redact a complete structured text field or diagnostic before publication.
    ///
    /// # Errors
    /// Suppress the field on error. Never publish its source as a fallback.
    pub fn redact_text(&self, bytes: &[u8]) -> Result<RedactedText, OutputSuppressed> {
        self.redactor.text(bytes)
    }

    /// Reject sensitive source paths before resolving, returning or persisting
    /// them. M7.5 applies containment and file-type checks separately.
    ///
    /// # Errors
    /// Discard the path on error. Never use a substituted path for file lookup.
    pub fn check_artifact_path<'a>(&self, bytes: &'a [u8]) -> Result<&'a str, OutputSuppressed> {
        self.redactor.artifact_path(bytes)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StageLaunch {
    assignment: ExecutionCredentialScope,
    stage: EnvironmentStage,
    versions: Vec<SecretVersionId>,
}

impl StageLaunch {
    #[must_use]
    pub const fn assignment(&self) -> ExecutionCredentialScope {
        self.assignment
    }

    #[must_use]
    pub const fn stage(&self) -> EnvironmentStage {
        self.stage
    }

    #[must_use]
    pub fn versions(&self) -> &[SecretVersionId] {
        &self.versions
    }
}

pub struct StartedStage<'a> {
    child: Child,
    launch: StageLaunch,
    redactor: &'a Redactor,
}

#[derive(Debug)]
pub struct StageOutput {
    pub status: ExitStatus,
    pub stdout: Result<RedactedText, OutputSuppressed>,
    pub stderr: Result<RedactedText, OutputSuppressed>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StageCollectionFailure {
    Deadline,
    WaitFailed,
}

impl StartedStage<'_> {
    #[must_use]
    pub const fn launch(&self) -> &StageLaunch {
        &self.launch
    }

    /// Capture both pipes concurrently. The lifecycle runner owns process-tree
    /// cleanup; this helper sets a deadline and kills its direct child on drop.
    ///
    /// # Errors
    /// Deadline or wait failure suppresses the process result. Per-stream
    /// errors are returned as typed suppression reasons.
    pub async fn collect(
        mut self,
        deadline: Duration,
    ) -> Result<StageOutput, StageCollectionFailure> {
        let stdout = self.child.stdout.take();
        let stderr = self.child.stderr.take();
        tokio::time::timeout(deadline, async {
            let (status, stdout, stderr) = tokio::join!(
                self.child.wait(),
                capture(stdout, self.redactor),
                capture(stderr, self.redactor),
            );
            Ok(StageOutput {
                status: status.map_err(|_| StageCollectionFailure::WaitFailed)?,
                stdout,
                stderr,
            })
        })
        .await
        .map_err(|_| StageCollectionFailure::Deadline)?
    }
}

async fn capture(
    reader: Option<impl AsyncRead + Unpin>,
    redactor: &Redactor,
) -> Result<RedactedText, OutputSuppressed> {
    let mut reader = reader.ok_or(OutputSuppressed::ReadFailed)?;
    let mut buffer = Some(Zeroizing::new(Vec::new()));
    let mut chunk = Zeroizing::new(vec![0_u8; 8192]);
    loop {
        let count = reader
            .read(&mut chunk)
            .await
            .map_err(|_| OutputSuppressed::ReadFailed)?;
        if count == 0 {
            break;
        }
        if let Some(captured) = &mut buffer {
            if captured.len() + count > MAX_TEXT_BYTES {
                // Erase the captured bytes and drain without retaining further
                // output. A logging cap must not cause SIGPIPE in the stage.
                buffer = None;
            } else {
                if captured.is_empty() {
                    captured.reserve_exact(MAX_TEXT_BYTES);
                }
                captured.extend_from_slice(&chunk[..count]);
            }
        }
        chunk[..count].zeroize();
    }
    redactor.text(&buffer.ok_or(OutputSuppressed::TooLarge)?)
}
