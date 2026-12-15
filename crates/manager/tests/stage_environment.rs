#![cfg(target_os = "linux")]

use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs,
    path::Path,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose};
use linex_application::{
    BoxFuture, ProtocolSecret,
    codex_credentials::execution::ExecutionCredentialScope,
    connections::{
        CredentialBinding, CredentialEncryption, EncryptedCredential, EncryptionFailure,
    },
    secrets::{
        AdmittedSecret, ExecutionSecretRepository, SecretUse, SecretUseFailure, SecretValue,
        environment::{
            AdmittedEnvironment, EnvironmentStageAdmission, EnvironmentWorkerProofs,
            admit_authorized_stage,
        },
    },
};
use linex_domain::{
    CorrelationId, DomainEventId, ExecutionId, OrganizationId, ProjectId, SecretVersionId, TaskId,
    project_settings::EnvironmentStage,
};
use linex_manager::stage_environment::{
    OutputSuppressed, StageAgent, StageCommand, StageEnvironment, StageSetupFailure,
};

const GENERATION: &[u8] = b"synthetic-current-worker-generation";
const CAPABILITY: &[u8] = b"synthetic-current-environment-stage-capability";
const STAGES: [(EnvironmentStage, &str, &str); 5] = [
    (
        EnvironmentStage::Bootstrap,
        "BOOTSTRAP_VALUE",
        "synthetic-bootstrap:/ a+♪",
    ),
    (
        EnvironmentStage::Codex,
        "CODEX_VALUE",
        "synthetic-codex:/ b+♪",
    ),
    (
        EnvironmentStage::AppStart,
        "APP_START_VALUE",
        "synthetic-app-start:/ c+♪",
    ),
    (
        EnvironmentStage::Validation,
        "VALIDATION_VALUE",
        "synthetic-validation:/ d+♪",
    ),
    (
        EnvironmentStage::AppStop,
        "APP_STOP_VALUE",
        "synthetic-app-stop:/ e+♪",
    ),
];

struct AdmissionFixture {
    scope: ExecutionCredentialScope,
    versions: BTreeMap<EnvironmentStage, SecretVersionId>,
    empty_version: SecretVersionId,
    repository_calls: AtomicUsize,
    select_bindings: bool,
    deny_secret: bool,
    reply_as: Option<EnvironmentStage>,
}

impl AdmissionFixture {
    fn new() -> Self {
        Self {
            scope: ExecutionCredentialScope {
                organization: OrganizationId::generate(),
                project: ProjectId::generate(),
                task: TaskId::generate(),
                execution: ExecutionId::generate(),
                assignment: DomainEventId::generate(),
                fence: 1,
                correlation: CorrelationId::generate(),
            },
            versions: STAGES
                .map(|(stage, _, _)| (stage, SecretVersionId::generate()))
                .into(),
            empty_version: SecretVersionId::generate(),
            repository_calls: AtomicUsize::new(0),
            select_bindings: true,
            deny_secret: false,
            reply_as: None,
        }
    }
}

impl EnvironmentStageAdmission for AdmissionFixture {
    fn admit_stage<'a>(
        &'a self,
        proofs: EnvironmentWorkerProofs<'a>,
        stage: EnvironmentStage,
    ) -> BoxFuture<'a, Result<AdmittedEnvironment, SecretUseFailure>> {
        Box::pin(async move {
            if proofs.generation_identity.expose() != GENERATION
                || proofs.execution_capability.expose() != CAPABILITY
            {
                return Err(SecretUseFailure::AssignmentUnavailable);
            }
            admit_authorized_stage(
                self,
                &UnusedEncryption,
                self.scope,
                self.reply_as.unwrap_or(stage),
            )
            .await
        })
    }
}

impl ExecutionSecretRepository for AdmissionFixture {
    fn admit_secret_use<'a>(
        &'a self,
        scope: ExecutionCredentialScope,
        requested: SecretUse<'a>,
        _: &'a dyn CredentialEncryption,
    ) -> BoxFuture<'a, Result<Vec<AdmittedSecret>, SecretUseFailure>> {
        Box::pin(async move {
            self.repository_calls.fetch_add(1, Ordering::Relaxed);
            if scope != self.scope {
                return Err(SecretUseFailure::AssignmentUnavailable);
            }
            let SecretUse::Environment(stage) = requested else {
                return Err(SecretUseFailure::SecretUnavailable);
            };
            if self.deny_secret {
                return Err(SecretUseFailure::SecretUnavailable);
            }
            if !self.select_bindings {
                return Ok(Vec::new());
            }
            let (_, name, value) = STAGES
                .into_iter()
                .find(|&(key, _, _)| key == stage)
                .unwrap();
            let encoded =
                SecretValue::environment(&ProtocolSecret::new(value.as_bytes().to_vec())).unwrap();
            let mut bindings = vec![AdmittedSecret {
                version: self.versions[&stage],
                environment_name: Some(name.into()),
                material: ProtocolSecret::new(encoded.encoded().expose().to_vec()),
            }];
            if stage == EnvironmentStage::Bootstrap {
                bindings.push(AdmittedSecret {
                    version: self.empty_version,
                    environment_name: Some("EMPTY_VALUE".into()),
                    material: ProtocolSecret::new(vec![1]),
                });
            }
            Ok(bindings)
        })
    }
}

struct UnusedEncryption;

impl CredentialEncryption for UnusedEncryption {
    fn encrypt(
        &self,
        _: CredentialBinding,
        _: &ProtocolSecret,
    ) -> Result<EncryptedCredential, EncryptionFailure> {
        Err(EncryptionFailure)
    }

    fn decrypt(
        &self,
        _: CredentialBinding,
        _: &EncryptedCredential,
    ) -> Result<ProtocolSecret, EncryptionFailure> {
        Err(EncryptionFailure)
    }

    fn key_versions(&self) -> Vec<String> {
        Vec::new()
    }
}

fn agent_identity() -> (StageAgent, u32) {
    fn id(flag: &str) -> u32 {
        let output = Command::new("id").arg(flag).output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout)
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    }
    let uid = id("-u");
    let (uid, gid) = if uid == 0 {
        (65_534, 65_534)
    } else {
        (uid, id("-g"))
    };
    (StageAgent::new(uid, gid).unwrap(), uid)
}

fn proofs<'a>(
    generation: &'a ProtocolSecret,
    capability: &'a ProtocolSecret,
) -> EnvironmentWorkerProofs<'a> {
    EnvironmentWorkerProofs {
        generation_identity: generation,
        execution_capability: capability,
    }
}

#[test]
#[ignore = "launched by the unprivileged Supervisor child contract"]
fn environment_child_fixture() {
    use std::io::{Read as _, Write as _};

    let status = fs::read_to_string("/proc/self/status").unwrap();
    let uid = status
        .lines()
        .find(|line| line.starts_with("Uid:"))
        .unwrap()
        .split_whitespace()
        .nth(2)
        .unwrap();
    assert_ne!(uid, "0");
    assert_eq!(uid, std::env::var("FIXTURE_EXPECT_UID").unwrap());
    assert_eq!(std::env::var("FIXTURE_BASELINE").unwrap(), "approved");
    assert!(std::env::var_os("PATH").is_none());
    assert!(fs::read_dir(".").unwrap().next().is_none());

    let mut prompt = [0];
    assert_eq!(std::io::stdin().read(&mut prompt).unwrap(), 0);

    let selected = std::env::var("FIXTURE_SELECT").unwrap();
    let args = fs::read("/proc/self/cmdline").unwrap();
    if selected == "BOOTSTRAP_VALUE" {
        assert_eq!(std::env::var("EMPTY_VALUE").as_deref(), Ok(""));
    } else {
        assert!(std::env::var_os("EMPTY_VALUE").is_none());
    }
    for (_, name, value) in STAGES {
        let encoded = general_purpose::STANDARD.encode(value);
        for material in [value, &encoded] {
            assert!(
                !args
                    .windows(material.len())
                    .any(|window| window == material.as_bytes())
            );
        }
        if name == selected {
            assert!(matches!(std::env::var(name).as_deref(), Ok(actual) if actual == value));
            let (prefix, suffix) = value.split_at(13);
            let mut out = std::io::stdout().lock();
            write!(out, "delivery:{prefix}").unwrap();
            out.flush().unwrap();
            writeln!(out, "{suffix}").unwrap();
            eprintln!("diagnostic:{encoded}");
        } else {
            assert!(std::env::var_os(name).is_none());
        }
    }
    println!("process verified");
}

#[tokio::test]
#[allow(
    clippy::too_many_lines,
    reason = "the same execution verifies successive process environments and later redaction"
)]
async fn each_stage_delivers_only_its_pin_to_a_real_unprivileged_child() {
    let fixture = AdmissionFixture::new();
    let (agent, uid) = agent_identity();
    let mut supervisor = StageEnvironment::new(fixture.scope, agent);
    let generation = ProtocolSecret::new(GENERATION.to_vec());
    let capability = ProtocolSecret::new(CAPABILITY.to_vec());
    let executable = std::env::current_exe().unwrap();
    let workdir = std::env::temp_dir().join(format!("linex-m56-{}", fixture.scope.execution));
    fs::create_dir(&workdir).unwrap();
    let args = [
        "--exact",
        "environment_child_fixture",
        "--ignored",
        "--nocapture",
    ]
    .map(OsStr::new);

    for (stage, name, _) in STAGES {
        let mut baseline = BTreeMap::from([
            ("FIXTURE_EXPECT_UID".into(), OsString::from(uid.to_string())),
            ("FIXTURE_BASELINE".into(), "approved".into()),
            ("FIXTURE_SELECT".into(), OsString::from(name)),
        ]);
        baseline.insert(name.into(), "overridden approved baseline value".into());
        let started = supervisor
            .start(
                &fixture,
                proofs(&generation, &capability),
                StageCommand {
                    stage,
                    program: &executable,
                    current_dir: &workdir,
                    args: &args,
                    approved_environment: &baseline,
                },
            )
            .await
            .unwrap();
        assert_eq!(started.launch().assignment(), fixture.scope);
        assert_eq!(started.launch().stage(), stage);
        let mut expected_versions = vec![fixture.versions[&stage]];
        if stage == EnvironmentStage::Bootstrap {
            expected_versions.push(fixture.empty_version);
        }
        assert_eq!(started.launch().versions(), expected_versions);
        let outcome = started.collect(Duration::from_secs(5)).await.unwrap();
        assert!(outcome.status.success(), "{outcome:?}");
        let stdout = outcome.stdout.unwrap();
        let stderr = outcome.stderr.unwrap();
        assert!(stdout.as_str().contains("process verified"));
        assert!(
            stdout
                .as_str()
                .contains(&format!("delivery:[REDACTED: {name}]"))
        );
        assert!(
            stderr
                .as_str()
                .contains(&format!("diagnostic:[REDACTED: {name}]"))
        );
        for (_, name, value) in STAGES {
            assert!(std::env::var_os(name).is_none());
            for material in [value, &general_purpose::STANDARD.encode(value)] {
                assert!(!stdout.as_str().contains(material));
                assert!(!stderr.as_str().contains(material));
            }
        }
        assert!(fs::read_dir(&workdir).unwrap().next().is_none());
    }

    let (_, name, value) = STAGES[0];
    assert_eq!(
        supervisor
            .redact_text(format!("previous stage error: {value}").as_bytes())
            .unwrap()
            .as_str(),
        format!("previous stage error: [REDACTED: {name}]")
    );
    let path = format!(
        "evidence/{}.png",
        general_purpose::URL_SAFE_NO_PAD.encode(value)
    );
    assert_eq!(
        supervisor.check_artifact_path(path.as_bytes()),
        Err(OutputSuppressed::SensitivePath)
    );
    assert_eq!(
        supervisor
            .check_artifact_path(b"evidence/approved.png")
            .unwrap(),
        "evidence/approved.png"
    );
    let unconfigured = AdmissionFixture {
        select_bindings: false,
        ..AdmissionFixture::new()
    };
    let mut default_supervisor = StageEnvironment::new(unconfigured.scope, agent);
    let baseline = BTreeMap::from([
        ("FIXTURE_EXPECT_UID".into(), OsString::from(uid.to_string())),
        ("FIXTURE_BASELINE".into(), "approved".into()),
        ("FIXTURE_SELECT".into(), "".into()),
    ]);
    let started = default_supervisor
        .start(
            &unconfigured,
            proofs(&generation, &capability),
            StageCommand {
                stage: EnvironmentStage::Codex,
                program: &executable,
                current_dir: &workdir,
                args: &args,
                approved_environment: &baseline,
            },
        )
        .await
        .unwrap();
    assert!(started.launch().versions().is_empty());
    let outcome = started.collect(Duration::from_secs(5)).await.unwrap();
    assert!(outcome.status.success(), "{outcome:?}");
    assert!(
        outcome
            .stdout
            .unwrap()
            .as_str()
            .contains("process verified")
    );
    assert_eq!(outcome.stderr.unwrap().as_str(), "");
    fs::remove_dir(&workdir).unwrap();
}

#[tokio::test]
async fn stage_requires_both_proofs_and_current_scope_and_only_reports_successful_spawn() {
    let mut fixture = AdmissionFixture::new();
    let (agent, _) = agent_identity();
    let mut supervisor = StageEnvironment::new(fixture.scope, agent);
    let wrong = ProtocolSecret::new(b"synthetic-expired-or-wrong-audience".to_vec());
    let generation = ProtocolSecret::new(GENERATION.to_vec());
    let capability = ProtocolSecret::new(CAPABILITY.to_vec());
    let baseline = BTreeMap::new();
    let request = || StageCommand {
        stage: EnvironmentStage::Codex,
        program: Path::new("/nonexistent/linex-fixture-process"),
        current_dir: Path::new("/"),
        args: &[],
        approved_environment: &baseline,
    };
    for (identity, cap) in [(&generation, &wrong), (&wrong, &capability)] {
        assert!(matches!(
            supervisor
                .start(&fixture, proofs(identity, cap), request())
                .await,
            Err(StageSetupFailure::AssignmentUnavailable)
        ));
    }
    assert_eq!(fixture.repository_calls.load(Ordering::Relaxed), 0);
    fixture.scope.fence += 1;
    assert!(matches!(
        supervisor
            .start(&fixture, proofs(&generation, &capability), request())
            .await,
        Err(StageSetupFailure::AssignmentUnavailable)
    ));
    fixture.scope.fence -= 1;
    fixture.reply_as = Some(EnvironmentStage::Bootstrap);
    assert!(matches!(
        supervisor
            .start(&fixture, proofs(&generation, &capability), request())
            .await,
        Err(StageSetupFailure::AssignmentUnavailable)
    ));
    fixture.reply_as = None;
    fixture.deny_secret = true;
    let denied = supervisor
        .start(&fixture, proofs(&generation, &capability), request())
        .await;
    assert!(matches!(denied, Err(StageSetupFailure::SecretUnavailable)));
    assert_eq!(
        StageSetupFailure::SecretUnavailable.code(),
        "secret_unavailable"
    );
    fixture.deny_secret = false;
    assert!(matches!(
        supervisor
            .start(&fixture, proofs(&generation, &capability), request())
            .await,
        Err(StageSetupFailure::StartFailed)
    ));
}
