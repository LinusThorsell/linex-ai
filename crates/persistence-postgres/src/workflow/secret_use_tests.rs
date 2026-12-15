//! Registry, settings, workflow and rotation contract across independent Manager pools.
use super::*;
use linex_application::{
    ViewSecretMetadata,
    project_settings::ReplaceProjectSettings,
    secrets::{
        CreateGrant, CreateSecret, EncryptedSecretValue, ExecutionSecretRepository,
        ProjectSecretReader, SecretChange, SecretRepository, SecretUse, SecretUseFailure,
        SecretValue,
    },
};
use linex_domain::{
    AdministrativeReason, EnvironmentStage, SecretId, SecretReference, secrets::GrantScope,
};

const CANARY: &[u8] = b"synthetic-project-secret-rotation-canary";

fn value(keys: &Key<'_>, f: &Fixture, secret: SecretId, bytes: &[u8]) -> EncryptedSecretValue {
    let value = SecretValue::environment(&ProtocolSecret::new(bytes.to_vec())).unwrap();
    EncryptedSecretValue::seal(keys, f.owner.organization_id(), secret, &value).unwrap()
}

type EnvelopeParts = (String, Vec<u8>, Vec<u8>);

async fn force_envelope(
    f: &Fixture,
    secret: SecretId,
    envelope: Option<EnvelopeParts>,
) -> EnvelopeParts {
    let mut migration = migration_connection(&f.migration).await;
    let mut tx = migration.begin().await.unwrap();
    sqlx::query("ALTER TABLE linex.secret_value_envelopes NO FORCE ROW LEVEL SECURITY")
        .execute(&mut *tx)
        .await
        .unwrap();
    let org = f.owner.organization_id();
    let original = sqlx::query_as(
        "SELECT key_version,nonce,ciphertext FROM linex.secret_value_envelopes
        WHERE organization_id=$1 AND secret_id=$2 ORDER BY version_id LIMIT 1",
    )
    .bind(org.as_uuid())
    .bind(secret.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    if let Some((key, nonce, ciphertext)) = envelope {
        sqlx::query("UPDATE linex.secret_value_envelopes SET key_version=$3,nonce=$4,ciphertext=$5
            WHERE organization_id=$1 AND secret_id=$2 AND version_id=(
                SELECT version_id FROM linex.secret_value_envelopes WHERE organization_id=$1 AND secret_id=$2 ORDER BY version_id LIMIT 1)")
            .bind(org.as_uuid()).bind(secret.as_uuid()).bind(key).bind(nonce).bind(ciphertext)
            .execute(&mut *tx).await.unwrap();
    }
    sqlx::query("ALTER TABLE linex.secret_value_envelopes FORCE ROW LEVEL SECURITY")
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    original
}

async fn rotate(f: &Fixture, keys: &KeyFixture, secret: SecretId) {
    let previous = force_envelope(f, secret, None).await;
    let authority = KeyLifecycleAuthority::reauthorize(
        f.admin.administrator_id(),
        GitHubUserId::new(41001).unwrap(),
        CorrelationId::generate(),
        &BTreeSet::from([41001]),
    )
    .unwrap();
    let rotation = f
        .first
        .start_key_rotation(authority, OLD, NEW, RotationReason::ScheduledRotation, keys)
        .await
        .unwrap();
    for _ in 0..16 {
        if !f
            .second
            .advance_key_rotation(authority, rotation, keys)
            .await
            .unwrap()
        {
            break;
        }
    }
    let covered_through = UtcTimestamp::from_offset_datetime(
        sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(&f.second.pool)
            .await
            .unwrap(),
    )
    .unwrap();
    let backup = BackupEvidence {
        evidence_id: CorrelationId::generate(),
        kind: BackupEvidenceKind::SeparateRecovery,
        covered_through,
    };
    // Simulate a live source envelope after the verification watermark.
    let rotated = force_envelope(f, secret, Some(previous)).await;
    assert_eq!(
        f.first
            .retire_credential_key(
                authority,
                rotation,
                backup,
                RotationReason::ScheduledRotation
            )
            .await
            .unwrap_err(),
        linex_application::key_lifecycle::KeyLifecycleFailure::LiveReference,
    );
    force_envelope(f, secret, Some(rotated)).await;
    f.first
        .retire_credential_key(
            authority,
            rotation,
            backup,
            RotationReason::ScheduledRotation,
        )
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires disposable PostgreSQL 18.6"]
#[allow(
    clippy::too_many_lines,
    reason = "one fixture tracks immutable pins through replacements, rotation and revocation"
)]
async fn postgres_m5_4_contract() {
    let mut f = fixture().await;
    let project = f.grant.scope().project_id().unwrap();
    let authority = ConnectionAuthority::Owner(f.owner);
    let envelopes = KeyFixture::default();
    let old = Key {
        fixture: &envelopes,
        write: OLD,
    };
    let id = SecretId::generate();
    let create = || CreateSecret {
        display_name: "Synthetic environment value".into(),
        value: value(&old, &f, id, CANARY),
        idempotency: test_idempotency(91),
    };
    let (a, b) = tokio::join!(
        f.first.create_secret(authority.clone(), create()),
        f.second.create_secret(authority.clone(), create())
    );
    let secret = a.unwrap();
    assert_eq!(b.unwrap(), secret);
    let first_version = secret.current_version_id.unwrap();
    verify_version_page_plan(&f, id).await;
    let other = ConnectionAuthority::Owner(f.other);
    assert_eq!(
        f.second
            .list_secret_versions(other, id, None, 25)
            .await
            .unwrap_err(),
        TenancyFailure::NotFound
    );

    let grant = f
        .first
        .create_grant(
            authority.clone(),
            CreateGrant {
                project,
                secret: id,
                scope: GrantScope::AgentEnvironment {
                    stages: vec![EnvironmentStage::Bootstrap, EnvironmentStage::Codex],
                },
                idempotency: test_idempotency(92),
            },
        )
        .await
        .unwrap();
    let reader = authorize_project::<ViewSecretMetadata>(f.second.as_ref(), f.user, project)
        .await
        .unwrap();
    let grants = f
        .second
        .list_project_grants(ProjectSecretReader::Project(reader), None, 25)
        .await
        .unwrap();
    assert_eq!(grants.items, vec![grant.clone()]);
    assert!(
        !serde_json::to_string(&grants.items)
            .unwrap()
            .as_bytes()
            .windows(CANARY.len())
            .any(|bytes| bytes == CANARY)
    );
    let admin = ConnectionAuthority::Administrator {
        context: f.scoped_admin,
        reason: AdministrativeReason::new("Verify synthetic registry metadata").unwrap(),
    };
    assert_eq!(
        f.second.list_secrets(admin, None, 25).await.unwrap().items,
        vec![secret]
    );

    for mut tx in [
        crate::context::begin_active_tenant(&f.first.pool, f.config.tenant_context())
            .await
            .unwrap(),
        crate::context::begin_platform(&f.second.pool, f.scoped_admin)
            .await
            .unwrap(),
    ] {
        let envelopes: i64 =
            sqlx::query_scalar("SELECT count(*) FROM linex.secret_value_envelopes")
                .fetch_one(&mut *tx)
                .await
                .unwrap();
        assert_eq!(envelopes, 0);
        tx.rollback().await.unwrap();
    }

    let current = f.first.current(f.config).await.unwrap();
    let mut requested = current.head.as_ref().unwrap().requested.clone();
    requested.secrets.push(SecretReference {
        grant_id: grant.id,
        version_id: first_version,
        environment_name: Some("SYNTHETIC_TOKEN".into()),
        stages: vec![EnvironmentStage::Bootstrap, EnvironmentStage::Codex],
    });
    let operator = authorize_operator(&f, project).await;
    let accepted = f
        .first
        .replace(
            operator,
            ReplaceProjectSettings {
                expected_project_revision: current.project_revision,
                expected_settings_number: Some(f.number),
                requested: requested.clone(),
            },
        )
        .await
        .unwrap();
    let foreign = f.second.current(f.foreign_config).await.unwrap();
    assert!(
        f.second
            .replace(
                f.foreign_config,
                ReplaceProjectSettings {
                    expected_project_revision: foreign.project_revision,
                    expected_settings_number: foreign.head.map(|head| head.number),
                    requested,
                }
            )
            .await
            .is_err()
    );
    assert_other_project_denied(&f, &accepted).await;
    f.settings = accepted.id;
    f.number = accepted.number;

    set_test_project_lifecycle(&f, project, "enabled").await;
    let (assignment, _) = assign(&f, "pinned-project-secret").await;
    let (left, right) = tokio::join!(
        f.first.change_secret(
            authority.clone(),
            id,
            Revision::new(1).unwrap(),
            SecretChange::Replace(value(&old, &f, id, b"synthetic replacement A"))
        ),
        f.second.change_secret(
            authority.clone(),
            id,
            Revision::new(1).unwrap(),
            SecretChange::Replace(value(&old, &f, id, b"synthetic replacement B"))
        ),
    );
    let (updated, stale) = match left {
        Ok(updated) => (updated, right.unwrap_err()),
        Err(stale) => (right.unwrap(), stale),
    };
    assert_eq!(stale, TenancyFailure::RevisionConflict);
    assert_ne!(updated.current_version_id, Some(first_version));

    rotate(&f, &envelopes, id).await;
    let new = Key {
        fixture: &envelopes,
        write: NEW,
    };
    let exposed = f
        .second
        .admit_secret_use(
            assignment,
            SecretUse::Environment(EnvironmentStage::Bootstrap),
            &new,
        )
        .await
        .unwrap();
    assert_eq!(exposed.len(), 1);
    assert_eq!(exposed[0].version, first_version);
    assert_eq!(&exposed[0].material.expose()[1..], CANARY);
    assert_eq!(
        f.second
            .admit_secret_use(
                ExecutionCredentialScope {
                    fence: assignment.fence + 1,
                    ..assignment
                },
                SecretUse::Environment(EnvironmentStage::Bootstrap),
                &new
            )
            .await
            .unwrap_err(),
        SecretUseFailure::AssignmentUnavailable
    );
    let retained = f.first.current(f.config).await.unwrap().head.unwrap();
    assert_eq!(retained.id, accepted.id);
    assert_eq!(retained.requested.secrets[0].version_id, first_version);

    let queued = new_task(&f, "waiting-for-project-secret").await;
    race_claim_with_revocation(&f, authority, id, first_version).await;
    assert_eq!(
        f.first
            .task_status(f.view, assignment.task)
            .await
            .unwrap()
            .lifecycle,
        TaskLifecycle::Assessing,
    );
    assert_eq!(
        f.second
            .admit_secret_use(
                assignment,
                SecretUse::Environment(EnvironmentStage::Codex),
                &new
            )
            .await
            .unwrap_err(),
        SecretUseFailure::SecretUnavailable
    );
    assert_eq!(&exposed[0].material.expose()[1..], CANARY);
    f.second.reconcile_codex_queue().await.unwrap();
    let paused = f.first.task_status(f.view, queued.id).await.unwrap();
    assert_eq!(
        paused.scheduling.reason,
        Some(PauseReason::SecretUnavailable)
    );
    let versions = f
        .second
        .list_secret_versions(ConnectionAuthority::Owner(f.owner), id, None, 25)
        .await
        .unwrap();
    assert_eq!(versions.items.len(), 2);
    assert!(
        versions
            .items
            .iter()
            .any(|version| version.id == first_version && version.revoked_at.is_some())
    );
    verify_project_restore(&mut f, project, grant.id, accepted.id, &new).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL 18.6"]
async fn postgres_m5_4_upgrade_contract() {
    let f = fixture_through(Some(27)).await;
    let queued = new_task(&f, "pre-secret-registry-migration").await;
    let seed = f.execution(queued.id, queued.revision);
    f.first.create_execution(f.grant, seed).await.unwrap();
    let current = f.first.current(f.config).await.unwrap();
    let mut unverified = current.head.unwrap().requested;
    unverified.secrets.push(SecretReference {
        grant_id: linex_domain::SecretGrantId::generate(),
        version_id: linex_domain::SecretVersionId::generate(),
        environment_name: Some("LEGACY_TOKEN".into()),
        stages: vec![EnvironmentStage::Bootstrap],
    });
    let old_reference = f
        .first
        .replace(
            f.config,
            ReplaceProjectSettings {
                expected_project_revision: current.project_revision,
                expected_settings_number: Some(f.number),
                requested: unverified.clone(),
            },
        )
        .await
        .unwrap();
    let runtime = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    migrate(&runtime, &f.migration).await;
    let mut tx = crate::context::begin_active_tenant(&f.second.pool, f.config.tenant_context())
        .await
        .unwrap();
    assert!(
        crate::secrets::settings_ready(
            &mut tx,
            f.owner.organization_id(),
            queued.project_id,
            f.settings
        )
        .await
        .unwrap()
    );
    assert!(
        !crate::secrets::settings_ready(
            &mut tx,
            f.owner.organization_id(),
            queued.project_id,
            old_reference.id
        )
        .await
        .unwrap()
    );
    let envelopes: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.secret_value_envelopes")
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    assert_eq!(envelopes, 0);
    tx.rollback().await.unwrap();
    let retained = f.second.current(f.config).await.unwrap().head.unwrap();
    assert_eq!(retained.requested, unverified);
}

#[allow(
    clippy::too_many_lines,
    reason = "one membership exercises each project role and a delayed revocation"
)]
async fn authorize_operator(
    f: &Fixture,
    project: ProjectId,
) -> AuthorizationGrant<ConfigureProjectSettings> {
    let membership = f
        .first
        .add_membership_as_owner(
            f.owner,
            AddMembershipCommand {
                membership_id: MembershipId::generate(),
                email: NormalizedEmail::new("w-member@example.invalid").unwrap(),
                role: OrganizationRole::Member,
                idempotency: test_idempotency(93),
            },
        )
        .await
        .unwrap()
        .membership;
    let roles =
        authorize_project::<ManageProjectRoleAssignments>(f.first.as_ref(), f.user, project)
            .await
            .unwrap();
    let assignment = f
        .first
        .add_project_role(
            roles,
            None,
            AddProjectRoleCommand {
                assignment_id: ProjectRoleAssignmentId::generate(),
                membership_id: membership.id,
                role: ProjectRole::Viewer,
                idempotency: test_idempotency(94),
            },
        )
        .await
        .unwrap()
        .assignment;
    assert!(
        authorize_project::<ViewSecretMetadata>(f.second.as_ref(), f.member, project)
            .await
            .is_err()
    );
    let developer = f
        .first
        .change_project_role(
            roles,
            None,
            assignment.id,
            assignment.revision,
            ProjectRole::Developer,
        )
        .await
        .unwrap();
    let reader = authorize_project::<ViewSecretMetadata>(f.second.as_ref(), f.member, project)
        .await
        .unwrap();
    assert_eq!(
        f.second
            .list_project_grants(ProjectSecretReader::Project(reader), None, 25)
            .await
            .unwrap()
            .items
            .len(),
        1
    );
    assert!(
        authorize_project::<ConfigureProjectSettings>(f.second.as_ref(), f.member, project)
            .await
            .is_err()
    );
    let viewer = f
        .second
        .change_project_role(
            roles,
            None,
            developer.id,
            developer.revision,
            ProjectRole::Viewer,
        )
        .await
        .unwrap();
    assert_eq!(
        f.first
            .list_project_grants(ProjectSecretReader::Project(reader), None, 25)
            .await
            .unwrap_err(),
        TenancyFailure::NotFound
    );
    let operator = f
        .first
        .change_project_role(
            roles,
            None,
            viewer.id,
            viewer.revision,
            ProjectRole::Operator,
        )
        .await
        .unwrap();
    let accepted =
        authorize_project::<ConfigureProjectSettings>(f.first.as_ref(), f.member, project)
            .await
            .unwrap();
    let downgraded = f
        .second
        .change_project_role(
            roles,
            None,
            operator.id,
            operator.revision,
            ProjectRole::Developer,
        )
        .await
        .unwrap();
    let current = f.first.current(f.config).await.unwrap();
    assert!(
        f.first
            .replace(
                accepted,
                ReplaceProjectSettings {
                    expected_project_revision: current.project_revision,
                    expected_settings_number: current.head.map(|head| head.number),
                    requested: linex_domain::ProjectSettings::default(),
                }
            )
            .await
            .is_err()
    );
    f.second
        .change_project_role(
            roles,
            None,
            downgraded.id,
            downgraded.revision,
            ProjectRole::Operator,
        )
        .await
        .unwrap();
    authorize_project::<ConfigureProjectSettings>(f.first.as_ref(), f.member, project)
        .await
        .unwrap()
}

async fn assert_other_project_denied(
    f: &Fixture,
    accepted: &linex_application::project_settings::SettingsRevision,
) {
    let project = ProjectRepository::create(
        f.first.as_ref(),
        f.owner,
        linex_application::projects::CreateProjectCommand {
            name: linex_domain::ProjectName::new("Other project in this tenant").unwrap(),
            idempotency: test_idempotency(95),
        },
    )
    .await
    .unwrap()
    .project;
    let config =
        authorize_project::<ConfigureProjectSettings>(f.second.as_ref(), f.user, project.id)
            .await
            .unwrap();
    assert!(
        f.second
            .replace(
                config,
                ReplaceProjectSettings {
                    expected_project_revision: project.revision,
                    expected_settings_number: None,
                    requested: accepted.requested.clone(),
                }
            )
            .await
            .is_err()
    );
}

async fn verify_project_restore(
    f: &mut Fixture,
    project: ProjectId,
    grant: linex_domain::SecretGrantId,
    settings: SettingsRevisionId,
    keys: &Key<'_>,
) {
    let current = ProjectRepository::configuration(f.first.as_ref(), f.config)
        .await
        .unwrap();
    let deleted = ProjectRepository::delete(
        f.first.as_ref(),
        f.owner,
        project,
        TransitionProjectCommand {
            expected: current.project.revision,
            transition: ProjectTransition::Delete,
            typed_name: Some(current.project.name.as_str().into()),
        },
    )
    .await
    .unwrap();
    ProjectRepository::restore(f.second.as_ref(), f.owner, project, deleted.revision)
        .await
        .unwrap();
    let current = f.first.current(f.config).await.unwrap();
    let retained = current.head.unwrap();
    assert_eq!(retained.id, settings);
    assert_eq!(retained.requested.secrets[0].grant_id, grant);
    let reader = authorize_project::<ViewSecretMetadata>(f.second.as_ref(), f.user, project)
        .await
        .unwrap();
    assert!(
        f.second
            .list_project_grants(ProjectSecretReader::Project(reader), None, 25)
            .await
            .unwrap()
            .items
            .is_empty()
    );
    let authority = ConnectionAuthority::Owner(f.owner);
    let list = f
        .first
        .list_secrets(authority.clone(), None, 25)
        .await
        .unwrap();
    let secret = list.items.first().unwrap();
    let mut requested = retained.requested;
    let version = secret.current_version_id.unwrap();
    requested.secrets[0].version_id = version;
    let mut command = ReplaceProjectSettings {
        expected_project_revision: current.project_revision,
        expected_settings_number: Some(retained.number),
        requested,
    };
    assert!(f.first.replace(f.config, command.clone()).await.is_err());
    let fresh = f
        .second
        .create_grant(
            authority.clone(),
            CreateGrant {
                project,
                secret: secret.id,
                scope: GrantScope::AgentEnvironment {
                    stages: vec![EnvironmentStage::Bootstrap, EnvironmentStage::Codex],
                },
                idempotency: test_idempotency(96),
            },
        )
        .await
        .unwrap();
    command.requested.secrets[0].grant_id = fresh.id;
    let approved = f.first.replace(f.config, command).await.unwrap();
    f.settings = approved.id;
    f.number = approved.number;
    set_test_project_lifecycle(f, project, "enabled").await;
    race_stage_with_removal(f, authority, secret, version, keys).await;
    assert!(
        f.first
            .list_project_grants(ProjectSecretReader::Project(reader), None, 25)
            .await
            .unwrap()
            .items
            .is_empty()
    );
}

async fn race_stage_with_removal(
    f: &Fixture,
    authority: ConnectionAuthority,
    secret: &linex_application::secrets::SecretMetadata,
    version: linex_domain::SecretVersionId,
    keys: &Key<'_>,
) {
    use std::time::Duration;
    let (assignment, _) = assign(f, "stage-racing-secret-removal").await;
    let (entered, release) =
        crate::context::install_organization_lock_barrier(f.owner.organization_id());
    let stage = f.first.admit_secret_use(
        assignment,
        SecretUse::Environment(EnvironmentStage::Bootstrap),
        keys,
    );
    let remove = async {
        tokio::time::timeout(Duration::from_secs(5), entered.wait())
            .await
            .unwrap();
        let write = f.second.change_secret(
            authority,
            secret.id,
            Revision::new(secret.revision).unwrap(),
            SecretChange::Remove,
        );
        tokio::pin!(write);
        let pending = tokio::time::timeout(Duration::from_millis(100), &mut write).await;
        release.wait().await;
        assert!(pending.is_err(), "removal must wait for stage admission");
        assert!(write.await.unwrap().removed_at.is_some());
    };
    let (exposed, ()) = tokio::join!(stage, remove);
    let exposed = exposed.unwrap();
    assert_eq!(exposed.len(), 1);
    assert_eq!(exposed[0].version, version);
    assert_eq!(
        f.second
            .admit_secret_use(
                assignment,
                SecretUse::Environment(EnvironmentStage::Codex),
                keys,
            )
            .await
            .unwrap_err(),
        SecretUseFailure::SecretUnavailable
    );
}

async fn verify_version_page_plan(f: &Fixture, secret: SecretId) {
    let mut connection = migration_connection(&f.migration).await;
    let mut fixture = connection.begin().await.unwrap();
    // Make the logical version pages large enough to exercise the composite
    // descending scan. These metadata fixtures are removed with the test database.
    sqlx::query("ALTER TABLE linex.secret_value_versions NO FORCE ROW LEVEL SECURITY")
        .execute(&mut *fixture)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO linex.secret_value_versions
        (organization_id,secret_id,id,kind,number,author_user_id,created_at)
        SELECT $1,$2,uuidv7(),'agent_environment',g,$3,clock_timestamp()
        FROM generate_series(1000,4000) g",
    )
    .bind(f.owner.organization_id().as_uuid())
    .bind(secret.as_uuid())
    .bind(f.owner.user_id().as_uuid())
    .execute(&mut *fixture)
    .await
    .unwrap();
    sqlx::query("ALTER TABLE linex.secret_value_versions FORCE ROW LEVEL SECURITY")
        .execute(&mut *fixture)
        .await
        .unwrap();
    fixture.commit().await.unwrap();
    sqlx::query("ANALYZE linex.secret_value_versions")
        .execute(&mut connection)
        .await
        .unwrap();
    let mut tx = crate::context::begin_active_tenant(&f.second.pool, f.config.tenant_context())
        .await
        .unwrap();
    let plan = sqlx::query_scalar::<_, String>(
        "EXPLAIN (FORMAT TEXT)
        SELECT id,number,created_at,revoked_at FROM linex.secret_value_versions
        WHERE organization_id=$1 AND secret_id=$2 AND number<2500 ORDER BY number DESC LIMIT 25",
    )
    .bind(f.owner.organization_id().as_uuid())
    .bind(secret.as_uuid())
    .fetch_all(&mut *tx)
    .await
    .unwrap()
    .join("\n");
    assert!(
        plan.contains(
            "Index Scan Backward using secret_value_versions_organization_id_secret_id_number_key"
        ),
        "{plan}"
    );
    tx.rollback().await.unwrap();
    let mut remove = connection.begin().await.unwrap();
    sqlx::query("ALTER TABLE linex.secret_value_versions NO FORCE ROW LEVEL SECURITY")
        .execute(&mut *remove)
        .await
        .unwrap();
    sqlx::query("DELETE FROM linex.secret_value_versions WHERE organization_id=$1 AND secret_id=$2 AND number>=1000")
        .bind(f.owner.organization_id().as_uuid()).bind(secret.as_uuid()).execute(&mut *remove).await.unwrap();
    sqlx::query("ALTER TABLE linex.secret_value_versions FORCE ROW LEVEL SECURITY")
        .execute(&mut *remove)
        .await
        .unwrap();
    remove.commit().await.unwrap();
}

async fn race_claim_with_revocation(
    f: &Fixture,
    authority: ConnectionAuthority,
    secret: SecretId,
    version: linex_domain::SecretVersionId,
) {
    use std::time::Duration;
    let key = "claim-racing-secret-revocation";
    let queued = new_task(f, key).await;
    let eligible = applied(
        observe(
            f,
            queued,
            VerifiedTaskSignal::Scheduling(TaskScheduling::ELIGIBLE),
        )
        .await,
    );
    let trigger = ExternalId::new("execution-test-trigger").unwrap();
    let item = work_item(f, key, &trigger);
    let project_revision = project_revision(f, eligible.project_id).await;
    let (entered, release) =
        crate::context::install_organization_lock_barrier(f.owner.organization_id());
    let claim = observe(
        f,
        eligible,
        VerifiedTaskSignal::Claim {
            seed: f.execution(eligible.id, eligible.revision),
            ticket: CurrentTaskTicket {
                item: &item,
                trigger_label: &trigger,
                automation_identity: None,
                project_revision,
                task_revision: eligible.revision,
            },
        },
    );
    let revoke = async {
        tokio::time::timeout(Duration::from_secs(5), entered.wait())
            .await
            .unwrap();
        let write = f.second.change_secret(
            authority,
            secret,
            Revision::new(2).unwrap(),
            SecretChange::RevokeVersion(version),
        );
        tokio::pin!(write);
        let pending = tokio::time::timeout(Duration::from_millis(100), &mut write).await;
        release.wait().await;
        assert!(
            pending.is_err(),
            "revocation must wait for the in-flight claim"
        );
        write.await.unwrap();
    };
    let (claim, ()) = tokio::join!(claim, revoke);
    assert_eq!(applied(claim).lifecycle, TaskLifecycle::Provisioning);
}
