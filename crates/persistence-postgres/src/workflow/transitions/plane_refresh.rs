use linex_application::{
    BoxFuture, TenancyFailure,
    connections::{
        CredentialBinding, CredentialType, EncryptedCredential,
        limiter::{self, Admission, RatePolicy, RequestPriority, Reservation},
    },
    plane_ingestion::{
        EligibilityFacts, PlaneCredentialAdmission, PlaneReadTarget, PlaneSetupQualification,
        SchedulingAuthority, evaluate_eligibility,
    },
    ports::providers::{ExternalId, RateObservation, Resource, ResourceScope, WorkItem},
    project_setup::{observation_time_is_current, validate_plane_setup},
    workflow::{
        WorkflowFailure,
        plane_refresh::{BrowserPlaneCommand, BrowserPlaneRefreshRepository, BrowserPlaneTarget},
        transitions::{
            CommandFacts, CommandReceipt, TaskCommandCapability, TicketEligibility,
            TicketProjectionUpdate, validate_command_capability,
        },
    },
};
use linex_domain::{
    AdministrativeReason, AuditEventId, ConnectionOperationId, CredentialVersionId,
    ProviderConnectionId, Revision, SettingsRevisionId,
    workflow::{
        HistoryError, TaskCommandKind, WorkflowOrigin,
        task::{BranchRecovery, TaskInput, TaskReason},
    },
};
use sqlx::Row;

use crate::{
    connections::{rate_state, save_rate},
    projects::setup::{decode_catalog, decode_git_setup},
};

use super::super::{
    PostgresPersistence, Scope, Tx, begin, db, internal, now, optional_timestamp,
    queries::require_stream_session, status, task, timestamp,
};
use super::{
    LockedTask,
    commands::{
        begin_admin, browser_evidence, require_expectations, submission_fingerprint,
        submission_replay, submit_command,
    },
    locked_facts,
};

async fn begin_refresh<'a, C: TaskCommandCapability>(
    repository: &'a PostgresPersistence,
    input: &BrowserPlaneCommand<C>,
) -> Result<(Tx<'a>, Scope), WorkflowFailure> {
    validate_command_capability::<C>(&input.command)?;
    if input.command.origin != WorkflowOrigin::Ui {
        return Err(HistoryError::InvalidInput.into());
    }
    let (mut tx, scope) = match (input.grant.platform_context(), &input.administrative_reason) {
        (Some(_), Some(_)) => begin_admin(repository, input.grant).await?,
        (None, None) => begin(repository, input.grant, true).await?,
        _ => return Err(TenancyFailure::Forbidden.into()),
    };
    require_stream_session(&mut tx, input.grant.actor_user_id(), input.session).await?;
    crate::context::restore_project_context(&mut tx, input.grant)
        .await
        .map_err(crate::connections::context_error)?;
    sqlx::query("SELECT pg_catalog.set_config('linex.browser_plane_session',$1,true),
                        pg_catalog.set_config('linex.browser_plane_verifier',encode($2,'hex'),true)")
        .bind(input.session.id.to_string()).bind(input.session.verifier.expose().as_slice())
        .execute(&mut *tx).await.map_err(db)?;
    Ok((tx, scope))
}

async fn candidate<C: TaskCommandCapability>(
    tx: &mut Tx<'_>,
    scope: Scope,
    input: &BrowserPlaneCommand<C>,
) -> Result<Option<LockedTask>, WorkflowFailure> {
    let command = &input.command;
    if matches!(
        command.kind,
        TaskCommandKind::Cancel | TaskCommandKind::Merge
    ) {
        return Ok(None);
    }
    let row = task(tx, scope, command.task_id).await?;
    let expected = Some(input.expected_state);
    let fingerprint = submission_fingerprint(scope, command, reason(input), expected)?;
    if submission_replay(tx, scope, command, &fingerprint, true)
        .await?
        .is_some()
    {
        return Ok(None);
    }
    let current = status(&row)?;
    require_expectations(current, command, expected)?;
    let mut evidence = browser_evidence(tx, scope, current.id).await?;
    if !evidence.project_prerequisites_current || evidence.eligibility.is_some() {
        return Ok(None);
    }
    evidence.eligibility = Some(TicketEligibility::Eligible);
    let locked = locked_facts(tx, scope, current).await?;
    let possible = locked
        .decide(
            evidence.apply(locked.facts(), command.kind),
            TaskInput::Command(command.kind),
        )
        .is_ok_and(|transition| transition.reason != TaskReason::InvariantViolation);
    Ok(possible.then_some(locked))
}

fn reason<C: TaskCommandCapability>(input: &BrowserPlaneCommand<C>) -> Option<&str> {
    input
        .administrative_reason
        .as_ref()
        .map(AdministrativeReason::as_str)
}

async fn load_target(
    tx: &mut Tx<'_>,
    scope: Scope,
    locked: &LockedTask,
) -> Result<Option<BrowserPlaneTarget>, WorkflowFailure> {
    enter_task_scope(tx, locked.status.id, locked.status.revision).await?;
    let row = sqlx::query(
        "SELECT p.revision,s.number AS setup_number,s.settings_id,r.number AS settings_number,
                t.plane_connection_id,t.plane_workspace,t.plane_project_id,t.plane_discovery_id,
                t.plane_work_item_id,c.revision AS connection_revision,c.current_version_id,
                r.effective->>'trigger_label' AS trigger_label,
                r.effective->>'in_progress_state' AS in_progress_state,
                r.effective->>'done_state' AS done_state,
                r.effective->>'plane_automation_identity' AS automation_identity,
                o.observed_at,o.labels::text,o.states::text,o.github::text
         FROM linex.tasks t JOIN linex.projects p
              ON (p.organization_id,p.id)=(t.organization_id,t.project_id)
         JOIN linex.project_provider_mappings m
              ON (m.organization_id,m.project_id,m.plane_connection_id,m.plane_workspace,m.plane_project_id,m.plane_discovery_id)=
                 (t.organization_id,t.project_id,t.plane_connection_id,t.plane_workspace,t.plane_project_id,t.plane_discovery_id)
         JOIN linex.project_setup_operations s
              ON (s.organization_id,s.project_id,s.number,s.project_revision,s.plane_connection_id)=
                 (p.organization_id,p.id,p.latest_setup_number,p.revision,t.plane_connection_id)
         JOIN linex.project_setup_observations o
              ON (o.organization_id,o.project_id,o.operation_id)=(s.organization_id,s.project_id,s.id)
         JOIN linex.project_settings_heads h
              ON (h.organization_id,h.project_id)=(p.organization_id,p.id)
         JOIN linex.project_settings_revisions r
              ON (r.organization_id,r.project_id,r.number,r.id)=(h.organization_id,h.project_id,h.number,s.settings_id)
         JOIN linex.plane_connections c
              ON (c.organization_id,c.id,c.revision,c.current_version_id)=
                 (s.organization_id,s.plane_connection_id,s.plane_connection_revision,s.plane_credential_version)
         JOIN linex.project_webhooks w
              ON (w.organization_id,w.project_id,w.current_version_id)=(s.organization_id,s.project_id,s.webhook_secret_version)
         WHERE (t.organization_id,t.project_id,t.id)=($1,$2,$3) AND s.state='succeeded' AND c.removed_at IS NULL
           AND EXISTS (SELECT 1 FROM linex.project_webhook_receipts a
               WHERE (a.organization_id,a.project_id,a.project_revision,a.secret_version_id,a.plane_connection_id,a.plane_project_id)=
                     (s.organization_id,s.project_id,s.project_revision,s.webhook_secret_version,t.plane_connection_id,t.plane_project_id))",
    ).bind(scope.org.as_uuid()).bind(scope.project.as_uuid()).bind(locked.status.id.as_uuid())
    .fetch_optional(&mut **tx).await.map_err(db)?;
    let Some(row) = row else { return Ok(None) };
    let observed_at = timestamp(&row, "observed_at")?;
    if !observation_time_is_current(observed_at, now(tx).await?)
        || !decode_git_setup(row.try_get("github").map_err(internal)?)?
            .is_some_and(|git| git.ready())
    {
        return Ok(None);
    }
    target_from_row(scope, &row, observed_at)
}

fn target_from_row(
    scope: Scope,
    row: &sqlx::postgres::PgRow,
    observed_at: linex_domain::UtcTimestamp,
) -> Result<Option<BrowserPlaneTarget>, WorkflowFailure> {
    let workspace = row
        .try_get::<String, _>("plane_workspace")
        .map_err(internal)?;
    let plane_project = row
        .try_get::<String, _>("plane_project_id")
        .map_err(internal)?;
    let resource_scope = ResourceScope {
        organization_id: scope.org,
        connection_id: ProviderConnectionId::from_uuid(
            row.try_get("plane_connection_id").map_err(internal)?,
        )
        .map_err(internal)?,
        namespace: ExternalId::new(format!("{workspace}/{plane_project}")).map_err(internal)?,
    };
    let (labels, states) = decode_catalog(row, &resource_scope)?;
    let label = row.try_get::<&str, _>("trigger_label").map_err(internal)?;
    let validated = validate_plane_setup(
        &resource_scope,
        label,
        row.try_get("in_progress_state").map_err(internal)?,
        row.try_get("done_state").map_err(internal)?,
        &labels,
        &states,
    )
    .map_err(internal)?;
    if !validated.ready() {
        return Ok(None);
    }
    let Some(trigger_label) = validated
        .labels
        .into_iter()
        .find(|requirement| requirement.name.as_str() == label)
        .and_then(|label| label.observed_ids.into_iter().next())
    else {
        return Ok(None);
    };
    Ok(Some(BrowserPlaneTarget {
        project_revision: Revision::new(row.try_get("revision").map_err(internal)?)
            .map_err(internal)?,
        connection_revision: Revision::new(row.try_get("connection_revision").map_err(internal)?)
            .map_err(internal)?,
        authorization_generation: scope.generation,
        read: PlaneReadTarget {
            resource: Resource {
                scope: resource_scope,
                id: ExternalId::new(
                    row.try_get::<String, _>("plane_work_item_id")
                        .map_err(internal)?,
                )
                .map_err(internal)?,
            },
            workspace,
            plane_project_id: ExternalId::new(plane_project).map_err(internal)?,
            plane_discovery_id: ConnectionOperationId::from_uuid(
                row.try_get("plane_discovery_id").map_err(internal)?,
            )
            .map_err(internal)?,
            settings_id: SettingsRevisionId::from_uuid(
                row.try_get("settings_id").map_err(internal)?,
            )
            .map_err(internal)?,
            settings_number: Revision::new(row.try_get("settings_number").map_err(internal)?)
                .map_err(internal)?,
            credential_version: CredentialVersionId::from_uuid(
                row.try_get("current_version_id").map_err(internal)?,
            )
            .map_err(internal)?,
            trigger_label,
            automation_identity: row
                .try_get::<Option<String>, _>("automation_identity")
                .map_err(internal)?
                .map(ExternalId::new)
                .transpose()
                .map_err(internal)?,
            setup: Some(PlaneSetupQualification {
                operation_number: Revision::new(row.try_get("setup_number").map_err(internal)?)
                    .map_err(internal)?,
                observed_at,
            }),
        },
    }))
}

async fn enter_task_scope(
    tx: &mut Tx<'_>,
    task: linex_domain::TaskId,
    revision: Revision,
) -> Result<(), WorkflowFailure> {
    sqlx::query(
        "SELECT pg_catalog.set_config('linex.browser_plane_task',$1,true),
                        pg_catalog.set_config('linex.browser_plane_task_revision',$2,true)",
    )
    .bind(task.to_string())
    .bind(revision.get().to_string())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

async fn require_current_pins<C: TaskCommandCapability>(
    tx: &mut Tx<'_>,
    scope: Scope,
    input: &BrowserPlaneCommand<C>,
    target: &BrowserPlaneTarget,
) -> Result<(), WorkflowFailure> {
    let command = &input.command;
    let setup = target.read.setup.ok_or(WorkflowFailure::StaleObservation)?;
    if target.authorization_generation != scope.generation
        || !observation_time_is_current(setup.observed_at, now(tx).await?)
    {
        return Err(WorkflowFailure::StaleObservation);
    }
    let row = task(tx, scope, command.task_id).await?;
    require_expectations(status(&row)?, command, Some(input.expected_state))?;
    let connection = target.read.resource.scope.connection_id.as_uuid();
    if row
        .try_get::<uuid::Uuid, _>("plane_connection_id")
        .map_err(internal)?
        != connection
    {
        return Err(WorkflowFailure::StaleObservation);
    }
    enter_task_scope(tx, command.task_id, command.expected_revision).await?;
    // Setup catalogs and settings revisions are immutable. The project revision,
    // latest setup, Git binding and current Plane credential fence those pins.
    let current = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM linex.projects p
          JOIN linex.project_task_git_bindings g
            ON (g.organization_id,g.project_id,g.setup_number)=(p.organization_id,p.id,p.latest_setup_number)
          JOIN linex.plane_connections c ON c.organization_id=p.organization_id
          WHERE (p.organization_id,p.id,p.revision,p.latest_setup_number)=($1,$2,$3,$4)
            AND p.lifecycle_state='enabled' AND NOT g.invalidated
            AND (c.id,c.revision,c.current_version_id)=($5,$6,$7) AND c.removed_at IS NULL)",
    ).bind(scope.org.as_uuid()).bind(scope.project.as_uuid()).bind(target.project_revision.get())
        .bind(setup.operation_number.get()).bind(connection)
        .bind(target.connection_revision.get()).bind(target.read.credential_version.as_uuid())
        .fetch_one(&mut **tx).await.map_err(db)?;
    if !current {
        return Err(WorkflowFailure::StaleObservation);
    }
    Ok(())
}

async fn require_target<C: TaskCommandCapability>(
    tx: &mut Tx<'_>,
    scope: Scope,
    input: &BrowserPlaneCommand<C>,
    target: &BrowserPlaneTarget,
) -> Result<(), WorkflowFailure> {
    let locked = candidate(tx, scope, input)
        .await?
        .ok_or(WorkflowFailure::PrerequisiteUnavailable)?;
    if load_target(tx, scope, &locked).await?.as_ref() != Some(target) {
        return Err(WorkflowFailure::StaleObservation);
    }
    Ok(())
}

impl BrowserPlaneRefreshRepository for PostgresPersistence {
    fn refresh_target<'a, C: TaskCommandCapability>(
        &'a self,
        input: &'a BrowserPlaneCommand<C>,
    ) -> BoxFuture<'a, Result<Option<BrowserPlaneTarget>, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, scope) = begin_refresh(self, input).await?;
            let target = if let Some(locked) = candidate(&mut tx, scope, input).await? {
                load_target(&mut tx, scope, &locked).await?
            } else {
                None
            };
            tx.commit().await.map_err(db)?;
            Ok(target)
        })
    }

    fn recheck_refresh<'a, C: TaskCommandCapability>(
        &'a self,
        input: &'a BrowserPlaneCommand<C>,
        target: &'a BrowserPlaneTarget,
    ) -> BoxFuture<'a, Result<(), WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, scope) = begin_refresh(self, input).await?;
            require_current_pins(&mut tx, scope, input, target).await?;
            tx.commit().await.map_err(db)?;
            Ok(())
        })
    }

    fn checkout_refresh<'a, C: TaskCommandCapability>(
        &'a self,
        input: &'a BrowserPlaneCommand<C>,
        target: &'a BrowserPlaneTarget,
        policy: RatePolicy,
    ) -> BoxFuture<'a, Result<PlaneCredentialAdmission, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, scope) = begin_refresh(self, input).await?;
            require_target(&mut tx, scope, input, target).await?;
            let connection = target.read.resource.scope.connection_id;
            let (mut state, now) = rate_state(&mut tx, scope.org, connection).await?;
            let admission = limiter::reserve(&mut state, policy, now, RequestPriority::Routine)?;
            save_rate(&mut tx, scope.org, connection, state).await?;
            let result = match admission {
                Admission::WaitUntil(reset) => PlaneCredentialAdmission::WaitUntil(reset),
                Admission::Reserved(reservation) => {
                    let (binding, encrypted) = load_credential(&mut tx, target).await?;
                    audit_admission(&mut tx, scope, input, target).await?;
                    PlaneCredentialAdmission::Granted {
                        binding,
                        encrypted,
                        reservation,
                    }
                }
            };
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }

    fn observe_refresh_rate<'a, C: TaskCommandCapability>(
        &'a self,
        input: &'a BrowserPlaneCommand<C>,
        target: &'a BrowserPlaneTarget,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'a, Result<(), WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, scope) = begin_refresh(self, input).await?;
            require_current_pins(&mut tx, scope, input, target).await?;
            let connection = target.read.resource.scope.connection_id;
            let (mut state, now) = rate_state(&mut tx, scope.org, connection).await?;
            limiter::observe(&mut state, reservation, &rate, throttled, now)?;
            save_rate(&mut tx, scope.org, connection, state).await?;
            tx.commit().await.map_err(db)?;
            Ok(())
        })
    }

    fn finish_refresh<'a, C: TaskCommandCapability>(
        &'a self,
        input: &'a BrowserPlaneCommand<C>,
        observation: Option<(&'a BrowserPlaneTarget, &'a WorkItem)>,
    ) -> BoxFuture<'a, Result<CommandReceipt, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, scope) = begin_refresh(self, input).await?;
            if let Some((target, item)) = observation
                && let Some(locked) = candidate(&mut tx, scope, input).await?
            {
                if load_target(&mut tx, scope, &locked).await?.as_ref() != Some(target)
                    || item.resource != target.read.resource
                {
                    return Err(WorkflowFailure::StaleObservation);
                }
                record_observation(&mut tx, scope, &locked, target, item).await?;
                let evidence = browser_evidence(&mut tx, scope, locked.status.id).await?;
                if !evidence
                    .apply(locked.facts(), input.command.kind)
                    .start_eligibility_current
                {
                    tx.commit().await.map_err(db)?;
                    return Err(WorkflowFailure::PrerequisiteUnavailable);
                }
            }
            submit_command(
                tx,
                scope,
                input.command.clone(),
                CommandFacts {
                    ticket: None,
                    branch: BranchRecovery::Unknown,
                },
                reason(input),
                Some(input.expected_state),
            )
            .await
        })
    }
}

async fn load_credential(
    tx: &mut Tx<'_>,
    target: &BrowserPlaneTarget,
) -> Result<(CredentialBinding, EncryptedCredential), WorkflowFailure> {
    let scope = &target.read.resource.scope;
    let version = target.read.credential_version;
    sqlx::query("SELECT pg_catalog.set_config('linex.browser_plane_credential',$1,true)")
        .bind(version.to_string())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    let row = sqlx::query(
        "SELECT algorithm,key_version,nonce,ciphertext FROM linex.plane_credential_versions
                          WHERE (organization_id,connection_id,id)=($1,$2,$3)",
    )
    .bind(scope.organization_id.as_uuid())
    .bind(scope.connection_id.as_uuid())
    .bind(version.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(TenancyFailure::Forbidden)?;
    Ok((
        CredentialBinding {
            organization_id: scope.organization_id,
            connection_id: scope.connection_id,
            version_id: version,
            credential_type: CredentialType::TicketApiKey,
        },
        EncryptedCredential {
            algorithm: row.try_get("algorithm").map_err(internal)?,
            key_version: row.try_get("key_version").map_err(internal)?,
            nonce: row.try_get("nonce").map_err(internal)?,
            ciphertext: row.try_get("ciphertext").map_err(internal)?,
        },
    ))
}

async fn audit_admission<C: TaskCommandCapability>(
    tx: &mut Tx<'_>,
    scope: Scope,
    input: &BrowserPlaneCommand<C>,
    target: &BrowserPlaneTarget,
) -> Result<(), WorkflowFailure> {
    let after = serde_json::json!({
        "task_id":input.command.task_id,
        "task_revision":input.command.expected_revision.get(),
        "command_kind":input.command.kind.as_str(),
        "connection_id":target.read.resource.scope.connection_id,
        "credential_version_id":target.read.credential_version,
    });
    sqlx::query("INSERT INTO linex.audit_events
        (id,actor_type,actor_user_id,effective_scope,organization_id,project_id,action,
         target_type,target_id,after_state,reason,correlation_id,occurred_at)
        VALUES($1,'authenticated_user',$2,$3,$4,$5,'workflow.ticket_refresh','project',$5,$6::jsonb,$7,$8,clock_timestamp())")
        .bind(AuditEventId::generate().as_uuid()).bind(input.grant.actor_user_id().as_uuid())
        .bind(if reason(input).is_some() { "platform_organization" } else { "organization" })
        .bind(scope.org.as_uuid()).bind(scope.project.as_uuid()).bind(after.to_string()).bind(reason(input))
        .bind(scope.correlation.as_uuid()).execute(&mut **tx).await.map_err(db)?;
    Ok(())
}

async fn record_observation(
    tx: &mut Tx<'_>,
    scope: Scope,
    locked: &LockedTask,
    target: &BrowserPlaneTarget,
    item: &WorkItem,
) -> Result<(), WorkflowFailure> {
    let id = locked.status.id.as_uuid();
    let row = sqlx::query(
        "SELECT work_item_metadata_at,work_item_eligibility,work_item_eligibility_revision
                          FROM linex.tasks WHERE (organization_id,project_id,id)=($1,$2,$3)",
    )
    .bind(scope.org.as_uuid())
    .bind(scope.project.as_uuid())
    .bind(id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let revision = row
        .try_get::<Option<i64>, _>("work_item_eligibility_revision")
        .map_err(internal)?;
    let prior = row
        .try_get::<Option<&str>, _>("work_item_eligibility")
        .map_err(internal)?;
    let prior = match (revision, prior) {
        (None, None) => None,
        (Some(revision), Some(eligibility)) => Some((
            Revision::new(revision).map_err(internal)?,
            TicketEligibility::parse(eligibility).ok_or_else(|| internal(()))?,
        )),
        _ => return Err(internal(())),
    };
    let authority = SchedulingAuthority::Current;
    let eligibility = TicketEligibility::from(evaluate_eligibility(&EligibilityFacts {
        item,
        trigger_label: &target.read.trigger_label,
        automation_identity: target.read.automation_identity.as_ref(),
        existing_task: false,
        authority,
    }));
    let provider_time = item.observation.provider_updated_at;
    let update = eligibility.qualify_observation(
        optional_timestamp(&row, "work_item_metadata_at")?,
        provider_time,
        prior,
        target.project_revision,
        authority,
    );
    let (advance, verdict) = match update {
        TicketProjectionUpdate::RenewEligibility(verdict) => (false, verdict),
        TicketProjectionUpdate::AdvanceMetadata(verdict) => (true, verdict),
        TicketProjectionUpdate::Preserve => return Ok(()),
        TicketProjectionUpdate::InvalidateEligibility => return Err(internal(())),
    };
    let setup = target.read.setup.ok_or_else(|| internal(()))?;
    sqlx::query(
        "UPDATE linex.tasks SET work_item_eligibility=$4,work_item_eligibility_revision=$5,
                    work_item_eligibility_at=clock_timestamp(),work_item_eligibility_setup_at=$6,
                    work_item_eligibility_setup_number=$7,
                    work_item_title=CASE WHEN $8 THEN $9 ELSE work_item_title END,
                    work_item_priority=CASE WHEN $8 THEN $10 ELSE work_item_priority END,
                    work_item_author=CASE WHEN $8 THEN $11 ELSE work_item_author END,
                    work_item_metadata_at=CASE WHEN $8 THEN $12 ELSE work_item_metadata_at END
                 WHERE (organization_id,project_id,id)=($1,$2,$3)",
    )
    .bind(scope.org.as_uuid())
    .bind(scope.project.as_uuid())
    .bind(id)
    .bind(verdict.as_str())
    .bind(target.project_revision.get())
    .bind(setup.observed_at.as_offset_datetime())
    .bind(setup.operation_number.get())
    .bind(advance)
    .bind(linex_application::workflow::queries::operational_title(
        item.title.as_str(),
    ))
    .bind(
        item.list_metadata
            .priority
            .map(linex_application::workflow::queries::TicketPriority::rank),
    )
    .bind(item.list_metadata.author.as_ref().map(ExternalId::as_str))
    .bind(provider_time.map(linex_domain::UtcTimestamp::as_offset_datetime))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}
