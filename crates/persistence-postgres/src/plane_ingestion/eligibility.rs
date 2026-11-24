use super::{Tx, finish_work, invalid, require_lease, unavailable};
use crate::{
    PostgresPersistence,
    connections::{rate_state, save_rate},
    context::begin_plane_work,
    projects::setup::{current_setup, observed_trigger_for_existing_task, stored_setup},
};
use linex_application::{
    BoxFuture, TenancyFailure, TenantContext,
    connections::{
        CredentialBinding, CredentialType, EncryptedCredential,
        limiter::{self, Admission, RatePolicy, RequestPriority, Reservation},
    },
    plane_ingestion::{
        Eligibility, EligibilityFacts, PlaneAssessment, PlaneCredentialAdmission,
        PlaneEligibilityRepository, PlaneReadTarget, PlaneSetupQualification, PlaneWorkKind,
        PlaneWorkLease, SchedulingAuthority, evaluate_eligibility,
    },
    ports::providers::{ExternalId, RateObservation, Resource, WorkItem},
    project_settings::{pin_latest_settings, settings_validation_complete},
    project_setup::git::GitSetupResult,
    workflow::transitions::{TicketEligibility, TicketProjectionUpdate},
};
use linex_domain::{AuditEventId, DomainEventId, ProjectLifecycle, Revision, TaskId, UtcTimestamp};
use sqlx::{Row, postgres::PgRow};

async fn begin(
    repository: &PostgresPersistence,
    context: TenantContext,
    lease: PlaneWorkLease,
) -> Result<(Tx<'_>, bool), TenancyFailure> {
    if lease.route.kind != PlaneWorkKind::Eligibility {
        return Err(TenancyFailure::Forbidden);
    }
    let mut tx = begin_plane_work(&repository.pool, context, lease.route)
        .await
        .map_err(unavailable)?;
    let active = sqlx::query_scalar::<_, bool>(
        "SELECT true FROM linex.organizations WHERE id=$1 AND lifecycle_state='active' FOR SHARE",
    )
    .bind(lease.route.organization.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(unavailable)?
    .unwrap_or(false);
    require_lease(&mut tx, lease).await?;
    Ok((tx, active))
}

async fn input(tx: &mut Tx<'_>, lease: PlaneWorkLease) -> Result<PgRow, TenancyFailure> {
    sqlx::query(
        "SELECT connection_id,plane_project_id,project_revision,connection_revision,secret_version_id,
                work_item_id,correlation_id
         FROM linex.plane_ingested_deliveries
         WHERE organization_id=$1 AND project_id=$2 AND delivery_id=$3
           AND processing_status='pending' AND project_confirmed AND event_kind IN ('item_created','item_updated')",
    )
    .bind(lease.route.organization.as_uuid())
    .bind(lease.route.project.as_uuid())
    .bind(lease.route.delivery.as_uuid())
    .fetch_optional(&mut **tx).await.map_err(unavailable)?.ok_or(TenancyFailure::Forbidden)
}

#[allow(
    clippy::too_many_lines,
    reason = "the scoped read target verifies setup and setting pins under one lock sequence"
)]
async fn current_target(
    tx: &mut Tx<'_>,
    lease: PlaneWorkLease,
    input: &PgRow,
) -> Result<Option<PlaneReadTarget>, TenancyFailure> {
    let route = lease.route;
    let revision =
        Revision::new(input.try_get("project_revision").map_err(invalid)?).map_err(invalid)?;
    let project = sqlx::query_as::<_, (String, Option<i64>)>(
        "SELECT lifecycle_state,latest_setup_number FROM linex.projects WHERE organization_id=$1 AND id=$2 AND ordinary_access
         AND lifecycle_state IN ('enabled','disabled') AND revision=$3 FOR UPDATE",
    )
    .bind(route.organization.as_uuid())
    .bind(route.project.as_uuid())
    .bind(revision.get())
    .fetch_optional(&mut **tx)
    .await
    .map_err(unavailable)?;
    let Some((lifecycle, latest_setup_number)) = project else {
        return Ok(None);
    };
    let (binding, head) = match current_setup(tx, route.organization, route.project).await {
        Ok(value) => value,
        Err(
            TenancyFailure::InvalidInput
            | TenancyFailure::NotFound
            | TenancyFailure::OrganizationSuspended,
        ) => return Ok(None),
        Err(error) => return Err(error),
    };
    let Some(mappings) = head.mappings.as_ref() else {
        return Ok(None);
    };
    if binding.plane_connection_id.as_uuid()
        != input
            .try_get::<uuid::Uuid, _>("connection_id")
            .map_err(invalid)?
        || binding.plane_connection_revision.get()
            != input
                .try_get::<i64, _>("connection_revision")
                .map_err(invalid)?
        || binding
            .webhook_secret_version
            .map(linex_domain::CredentialVersionId::as_uuid)
            != Some(
                input
                    .try_get::<uuid::Uuid, _>("secret_version_id")
                    .map_err(invalid)?,
            )
        || mappings.plane_project_id
            != input
                .try_get::<&str, _>("plane_project_id")
                .map_err(invalid)?
        || !settings_validation_complete(&head, Some(mappings))
    {
        return Ok(None);
    }
    let connection_current = sqlx::query_scalar::<_, bool>(
        "SELECT true FROM linex.plane_connections WHERE organization_id=$1 AND id=$2
         AND revision=$3 AND current_version_id=$4 AND removed_at IS NULL FOR SHARE",
    )
    .bind(route.organization.as_uuid())
    .bind(binding.plane_connection_id.as_uuid())
    .bind(binding.plane_connection_revision.get())
    .bind(binding.plane_credential_version.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(unavailable)?;
    if connection_current != Some(true) {
        return Ok(None);
    }
    let scope = &binding.plane_scope;
    let work_item = input.try_get::<&str, _>("work_item_id").map_err(invalid)?;
    let create_trigger = if lifecycle == "enabled" {
        qualified_trigger(
            tx,
            lease,
            revision,
            latest_setup_number,
            &head.effective.trigger_label,
        )
        .await?
    } else {
        None
    };
    let (trigger_label, setup, settings_id, settings_number) = if let Some((label, qualification)) =
        create_trigger
    {
        // The enabled lifecycle is granted only by the project's readiness gate.
        // Its unimplemented Codex, machine and secret validators remain blockers.
        let pin = pin_latest_settings(
            ProjectLifecycle::Enabled,
            true,
            route.project,
            route.organization,
            head.clone(),
        )
        .map_err(invalid)?;

        (
            label,
            Some(qualification),
            pin.reference().id(),
            pin.reference().number(),
        )
    } else {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM linex.tasks WHERE organization_id=$1 AND project_id=$2
              AND plane_connection_id=$3 AND plane_work_item_id=$4 AND lifecycle_state NOT IN ('completed','canceled','failed'))",
        ).bind(route.organization.as_uuid()).bind(route.project.as_uuid()).bind(scope.connection_id.as_uuid()).bind(work_item)
        .fetch_one(&mut **tx).await.map_err(unavailable)?;
        if !exists {
            return Ok(None);
        }
        let Some(label) =
            observed_trigger_for_existing_task(tx, &binding, &head.effective.trigger_label).await?
        else {
            return Ok(None);
        };
        (label, None, head.id, head.number)
    };
    Ok(Some(PlaneReadTarget {
        resource: Resource {
            scope: binding.plane_scope,
            id: ExternalId::new(
                input
                    .try_get::<String, _>("work_item_id")
                    .map_err(invalid)?,
            )
            .map_err(invalid)?,
        },
        workspace: mappings.plane_workspace.clone(),
        plane_project_id: ExternalId::new(mappings.plane_project_id.as_str()).map_err(invalid)?,
        plane_discovery_id: mappings.plane_discovery_id,
        settings_id,
        settings_number,
        setup,
        credential_version: binding.plane_credential_version,
        trigger_label,
        automation_identity: head
            .effective
            .plane_automation_identity
            .map(ExternalId::new)
            .transpose()
            .map_err(invalid)?,
    }))
}

async fn qualified_trigger(
    tx: &mut Tx<'_>,
    lease: PlaneWorkLease,
    revision: Revision,
    latest_setup_number: Option<i64>,
    label: &str,
) -> Result<Option<(ExternalId, PlaneSetupQualification)>, TenancyFailure> {
    let route = lease.route;
    let report = stored_setup(tx, route.organization, route.project, revision, true).await?;
    if !report.observation_current
        || !report.github.as_ref().is_some_and(GitSetupResult::ready)
        || report.webhook.last_authenticated_at.is_none()
    {
        return Ok(None);
    }
    let Some(validation) = report
        .plane
        .map(|plane| plane.validation)
        .filter(linex_application::project_setup::PlaneSetupValidation::ready)
    else {
        return Ok(None);
    };
    let operation_number = report
        .latest_operation
        .ok_or(TenancyFailure::Internal)?
        .number;
    if Some(operation_number.get()) != latest_setup_number {
        return Ok(None);
    }
    let qualification = PlaneSetupQualification {
        operation_number,
        observed_at: report.observed_at.ok_or(TenancyFailure::Internal)?,
    };
    Ok(validation
        .labels
        .into_iter()
        .find(|requirement| requirement.name.as_str() == label)
        .and_then(|requirement| requirement.observed_ids.into_iter().next())
        .map(|label| (label, qualification)))
}

async fn verify_target(
    tx: &mut Tx<'_>,
    active: bool,
    lease: PlaneWorkLease,
    target: &PlaneReadTarget,
) -> Result<(), TenancyFailure> {
    if !active {
        return Err(TenancyFailure::Forbidden);
    }
    let route = lease.route;
    let current = sqlx::query_scalar::<_, bool>(
        "SELECT true FROM linex.projects p
         JOIN linex.plane_ingested_deliveries d ON d.organization_id=p.organization_id AND d.project_id=p.id
         JOIN linex.project_provider_mappings m ON m.organization_id=p.organization_id AND m.project_id=p.id
         JOIN linex.project_webhooks h ON h.organization_id=p.organization_id AND h.project_id=p.id
         JOIN linex.project_settings_heads s ON s.organization_id=p.organization_id AND s.project_id=p.id
         JOIN linex.project_settings_revisions r ON r.organization_id=s.organization_id AND r.project_id=s.project_id AND r.number=s.number
         JOIN linex.plane_connections c ON c.organization_id=m.organization_id AND c.id=m.plane_connection_id
         WHERE p.organization_id=$1 AND p.id=$2 AND d.delivery_id=$3 AND d.processing_status='pending'
           AND p.ordinary_access AND p.revision=d.project_revision
           AND (p.lifecycle_state='enabled' OR ($10 AND p.lifecycle_state='disabled'))
           AND c.removed_at IS NULL AND c.revision=d.connection_revision AND c.current_version_id=$4
           AND h.current_version_id=d.secret_version_id AND m.plane_connection_id=d.connection_id
           AND m.plane_connection_id=$5 AND m.plane_project_id=d.plane_project_id AND d.work_item_id=$6
           AND m.plane_workspace=$7 AND m.plane_discovery_id=$8 AND r.id=$9
         FOR UPDATE OF p FOR SHARE OF c",
    )
    .bind(route.organization.as_uuid()).bind(route.project.as_uuid()).bind(route.delivery.as_uuid())
    .bind(target.credential_version.as_uuid()).bind(target.resource.scope.connection_id.as_uuid())
    .bind(target.resource.id.as_str()).bind(&target.workspace).bind(target.plane_discovery_id.as_uuid())
    .bind(target.settings_id.as_uuid()).bind(target.setup.is_none())
    .fetch_optional(&mut **tx).await.map_err(unavailable)?;
    if current != Some(true) {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(())
}

impl PlaneEligibilityRepository for PostgresPersistence {
    fn read_target(
        &self,
        context: TenantContext,
        lease: PlaneWorkLease,
    ) -> BoxFuture<'_, Result<Option<PlaneReadTarget>, TenancyFailure>> {
        Box::pin(async move {
            let (mut tx, active) = begin(self, context, lease).await?;
            let result = if active {
                let delivery = input(&mut tx, lease).await?;
                current_target(&mut tx, lease, &delivery).await?
            } else {
                None
            };
            tx.commit().await.map_err(unavailable)?;
            Ok(result)
        })
    }

    fn recheck_target<'a>(
        &'a self,
        context: TenantContext,
        lease: PlaneWorkLease,
        target: &'a PlaneReadTarget,
    ) -> BoxFuture<'a, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let (mut tx, active) = begin(self, context, lease).await?;
            verify_target(&mut tx, active, lease, target).await?;
            tx.commit().await.map_err(unavailable)
        })
    }

    fn checkout<'a>(
        &'a self,
        context: TenantContext,
        lease: PlaneWorkLease,
        target: &'a PlaneReadTarget,
        policy: RatePolicy,
        priority: RequestPriority,
    ) -> BoxFuture<'a, Result<PlaneCredentialAdmission, TenancyFailure>> {
        Box::pin(async move {
            let (mut tx, active) = begin(self, context, lease).await?;
            verify_target(&mut tx, active, lease, target).await?;
            let org = lease.route.organization;
            let connection = target.resource.scope.connection_id;
            let (mut state, now) = rate_state(&mut tx, org, connection).await?;
            let admission = limiter::reserve(&mut state, policy, now, priority)?;
            save_rate(&mut tx, org, connection, state).await?;
            let result = match admission {
                Admission::WaitUntil(reset) => PlaneCredentialAdmission::WaitUntil(reset),
                Admission::Reserved(reservation) => {
                    sqlx::query(
                        "SELECT pg_catalog.set_config('linex.plane_job_credential',$1,true)",
                    )
                    .bind(target.credential_version.to_string())
                    .execute(&mut *tx)
                    .await
                    .map_err(unavailable)?;
                    let row = sqlx::query(
                        "SELECT algorithm,key_version,nonce,ciphertext FROM linex.plane_credential_versions
                         WHERE organization_id=$1 AND connection_id=$2 AND id=$3",
                    )
                    .bind(org.as_uuid()).bind(connection.as_uuid()).bind(target.credential_version.as_uuid())
                    .fetch_optional(&mut *tx).await.map_err(unavailable)?.ok_or(TenancyFailure::Forbidden)?;
                    PlaneCredentialAdmission::Granted {
                        binding: CredentialBinding {
                            organization_id: org,
                            connection_id: connection,
                            version_id: target.credential_version,
                            credential_type: CredentialType::TicketApiKey,
                        },
                        encrypted: EncryptedCredential {
                            algorithm: row.try_get("algorithm").map_err(invalid)?,
                            key_version: row.try_get("key_version").map_err(invalid)?,
                            nonce: row.try_get("nonce").map_err(invalid)?,
                            ciphertext: row.try_get("ciphertext").map_err(invalid)?,
                        },
                        reservation,
                    }
                }
            };
            tx.commit().await.map_err(unavailable)?;
            Ok(result)
        })
    }

    fn record_rate<'a>(
        &'a self,
        context: TenantContext,
        lease: PlaneWorkLease,
        target: &'a PlaneReadTarget,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'a, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let (mut tx, active) = begin(self, context, lease).await?;
            verify_target(&mut tx, active, lease, target).await?;
            let org = lease.route.organization;
            let connection = target.resource.scope.connection_id;
            let (mut state, now) = rate_state(&mut tx, org, connection).await?;
            limiter::observe(&mut state, reservation, &rate, throttled, now)?;
            save_rate(&mut tx, org, connection, state).await?;
            tx.commit().await.map_err(unavailable)
        })
    }

    fn finish_eligibility(
        &self,
        context: TenantContext,
        lease: PlaneWorkLease,
        target: Option<PlaneReadTarget>,
        result: PlaneAssessment,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let (mut tx, active) = begin(self, context, lease).await?;
            let delivery = input(&mut tx, lease).await?;
            let current = if active {
                current_target(&mut tx, lease, &delivery).await?
            } else {
                None
            };
            let status = match (
                target
                    .as_ref()
                    .filter(|value| current.as_ref() == Some(*value)),
                result,
            ) {
                (Some(target), PlaneAssessment::Read(item)) => {
                    consider_task(&mut tx, lease, target, &item, &delivery).await?;
                    "decided"
                }
                (Some(_), PlaneAssessment::Retry(retry)) => {
                    finish_work(&mut tx, lease, Some(retry)).await?;
                    return tx.commit().await.map_err(unavailable);
                }
                (Some(target), PlaneAssessment::Missing) => {
                    clear_ticket_eligibility(&mut tx, lease, target).await?;
                    "decided"
                }
                (Some(_), PlaneAssessment::ProviderFailed) => "dead_letter",
                _ => "stale",
            };
            let route = lease.route;
            let updated = sqlx::query(
                "UPDATE linex.plane_ingested_deliveries SET processing_status=$4
                 WHERE organization_id=$1 AND project_id=$2 AND delivery_id=$3 AND processing_status='pending'",
            )
            .bind(route.organization.as_uuid()).bind(route.project.as_uuid()).bind(route.delivery.as_uuid())
            .bind(status).execute(&mut *tx).await.map_err(unavailable)?.rows_affected();
            if updated != 1 {
                return Err(TenancyFailure::Forbidden);
            }
            finish_work(&mut tx, lease, None).await?;
            tx.commit().await.map_err(unavailable)
        })
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one scoped transaction commits the item projection, task, event and audit"
)]
async fn consider_task(
    tx: &mut Tx<'_>,
    lease: PlaneWorkLease,
    target: &PlaneReadTarget,
    item: &WorkItem,
    input: &PgRow,
) -> Result<(), TenancyFailure> {
    if item.resource != target.resource {
        return Err(TenancyFailure::Forbidden);
    }
    let route = lease.route;
    let org = route.organization.as_uuid();
    let project = route.project.as_uuid();
    let connection = target.resource.scope.connection_id.as_uuid();
    let item_id = target.resource.id.as_str();
    let title = linex_application::workflow::queries::operational_title(item.title.as_str());
    let priority = item
        .list_metadata
        .priority
        .map(linex_application::workflow::queries::TicketPriority::rank);
    let author = item.list_metadata.author.as_ref().map(ExternalId::as_str);
    let observed = item.observation.provider_updated_at;
    let setup_at = target
        .setup
        .map(|setup| setup.observed_at.as_offset_datetime());
    let setup_number = target.setup.map(|setup| setup.operation_number.get());
    let authority = if target.setup.is_none() {
        SchedulingAuthority::ProjectBlocked
    } else {
        SchedulingAuthority::Current
    };
    let eligibility = evaluate_eligibility(&EligibilityFacts {
        item,
        trigger_label: &target.trigger_label,
        automation_identity: target.automation_identity.as_ref(),
        existing_task: false,
        authority,
    });
    let ticket_eligibility = TicketEligibility::from(eligibility);
    let project_revision =
        Revision::new(input.try_get("project_revision").map_err(invalid)?).map_err(invalid)?;
    let existing = sqlx::query(
        "SELECT id,work_item_metadata_at,work_item_eligibility,work_item_eligibility_revision
         FROM linex.tasks WHERE organization_id=$1 AND project_id=$2
         AND plane_connection_id=$3 AND plane_work_item_id=$4 AND plane_workspace=$5 AND plane_project_id=$6
         FOR UPDATE",
    )
    .bind(org).bind(project).bind(connection).bind(item_id).bind(&target.workspace)
    .bind(target.plane_project_id.as_str()).fetch_optional(&mut **tx).await.map_err(unavailable)?;
    if let Some(existing) = existing {
        let id = existing.try_get("id").map_err(invalid)?;
        let task = TaskId::from_uuid(id).map_err(invalid)?;
        let metadata_time = existing
            .try_get::<Option<time::OffsetDateTime>, _>("work_item_metadata_at")
            .map_err(invalid)?
            .map(UtcTimestamp::from_offset_datetime)
            .transpose()
            .map_err(invalid)?;
        let previous_eligibility = retained_eligibility(&existing)?;
        let correlation = linex_domain::CorrelationId::from_uuid(
            input.try_get("correlation_id").map_err(invalid)?,
        )
        .map_err(invalid)?;
        let change = linex_application::workflow::transitions::classify_plane_change(
            item,
            &target.trigger_label,
            target.automation_identity.as_ref(),
        );
        match ticket_eligibility.qualify_observation(
            metadata_time,
            observed,
            previous_eligibility,
            project_revision,
            authority,
        ) {
            TicketProjectionUpdate::Preserve => {}
            TicketProjectionUpdate::InvalidateEligibility => {
                clear_ticket_eligibility(tx, lease, target).await?;
            }
            TicketProjectionUpdate::RenewEligibility(eligible) => {
                sqlx::query(
                    "UPDATE linex.tasks SET work_item_eligibility=$4,
                        work_item_eligibility_revision=$5,work_item_eligibility_at=clock_timestamp(),
                        work_item_eligibility_setup_at=$6,work_item_eligibility_setup_number=$7
                     WHERE organization_id=$1 AND project_id=$2 AND id=$3",
                )
                .bind(org)
                .bind(project)
                .bind(id)
                .bind(eligible.as_str())
                .bind(project_revision.get())
                .bind(setup_at)
                .bind(setup_number)
                .execute(&mut **tx)
                .await
                .map_err(unavailable)?;
            }
            TicketProjectionUpdate::AdvanceMetadata(eligible) => {
                sqlx::query(
                    "UPDATE linex.tasks SET work_item_title=$4,work_item_priority=$5,
                        work_item_author=$6,work_item_metadata_at=$7,work_item_eligibility=$8,
                        work_item_eligibility_revision=$9,work_item_eligibility_at=clock_timestamp(),
                        work_item_eligibility_setup_at=$10,work_item_eligibility_setup_number=$11
                     WHERE organization_id=$1 AND project_id=$2 AND id=$3",
                )
                .bind(org)
                .bind(project)
                .bind(id)
                .bind(&title)
                .bind(priority)
                .bind(author)
                .bind(observed.map(UtcTimestamp::as_offset_datetime))
                .bind(eligible.as_str())
                .bind(project_revision.get())
                .bind(setup_at)
                .bind(setup_number)
                .execute(&mut **tx)
                .await
                .map_err(unavailable)?;
            }
        }
        return crate::workflow::observe_plane(tx, route, correlation, task, change).await;
    }
    if eligibility != Eligibility::Eligible {
        return Ok(());
    }
    let id = TaskId::generate().as_uuid();
    let at: time::OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut **tx)
        .await
        .map_err(unavailable)?;
    let inserted = sqlx::query(
        "INSERT INTO linex.tasks(id,organization_id,project_id,plane_connection_id,plane_discovery_id,plane_workspace,
         plane_project_id,plane_work_item_id,settings_revision_id,settings_number,lifecycle_state,scheduling_status,revision,created_at,updated_at,
         work_item_title,work_item_priority,work_item_author,work_item_metadata_at,
         work_item_eligibility,work_item_eligibility_revision,work_item_eligibility_at,
         work_item_eligibility_setup_at,work_item_eligibility_setup_number)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'queued','eligible',1,$11,$11,$12,$13,$14,$15,$16,$17,$11,$18,$19)
         ON CONFLICT(plane_connection_id,plane_work_item_id) DO NOTHING",
    )
    .bind(id).bind(org).bind(project).bind(connection).bind(target.plane_discovery_id.as_uuid())
    .bind(&target.workspace).bind(target.plane_project_id.as_str()).bind(item_id)
    .bind(target.settings_id.as_uuid()).bind(target.settings_number.get()).bind(at)
    .bind(title).bind(priority).bind(author).bind(observed.map(UtcTimestamp::as_offset_datetime))
    .bind(ticket_eligibility.as_str()).bind(project_revision.get()).bind(setup_at).bind(setup_number)
    .execute(&mut **tx).await.map_err(unavailable)?.rows_affected();
    if inserted == 0 {
        return Ok(());
    }
    let correlation: uuid::Uuid = input.try_get("correlation_id").map_err(invalid)?;
    sqlx::query(
        "INSERT INTO linex.task_events(id,organization_id,project_id,task_id,revision,prior_state,lifecycle_state,
         origin,reason_code,delivery_id,correlation_id,recorded_at,scheduling_status)
         VALUES($1,$2,$3,$4,1,NULL,'queued','plane','task_created',$5,$6,$7,'eligible')",
    )
    .bind(DomainEventId::generate().as_uuid()).bind(org).bind(project).bind(id)
    .bind(route.delivery.as_uuid()).bind(correlation).bind(at)
    .execute(&mut **tx).await.map_err(unavailable)?;
    sqlx::query(
        "INSERT INTO linex.audit_events(id,actor_type,actor_system,effective_scope,organization_id,project_id,
         action,target_type,target_id,after_state,correlation_id,occurred_at)
         VALUES($1,'system','manager','organization',$2,$3,'workflow.task_create','project',$3,
         jsonb_build_object('record_id',$4::uuid),$5,$6)",
    )
    .bind(AuditEventId::generate().as_uuid()).bind(org).bind(project).bind(id).bind(correlation).bind(at)
    .execute(&mut **tx).await.map_err(unavailable)?;
    Ok(())
}

async fn clear_ticket_eligibility(
    tx: &mut Tx<'_>,
    lease: PlaneWorkLease,
    target: &PlaneReadTarget,
) -> Result<(), TenancyFailure> {
    let route = lease.route;
    sqlx::query(
        "UPDATE linex.tasks SET work_item_eligibility=NULL,
         work_item_eligibility_revision=NULL,work_item_eligibility_at=NULL,
         work_item_eligibility_setup_at=NULL,work_item_eligibility_setup_number=NULL
         WHERE organization_id=$1 AND project_id=$2 AND plane_connection_id=$3
           AND plane_workspace=$4 AND plane_project_id=$5 AND plane_work_item_id=$6",
    )
    .bind(route.organization.as_uuid())
    .bind(route.project.as_uuid())
    .bind(target.resource.scope.connection_id.as_uuid())
    .bind(&target.workspace)
    .bind(target.plane_project_id.as_str())
    .bind(target.resource.id.as_str())
    .execute(&mut **tx)
    .await
    .map_err(unavailable)?;
    Ok(())
}

fn retained_eligibility(
    row: &PgRow,
) -> Result<Option<(Revision, TicketEligibility)>, TenancyFailure> {
    let revision = row
        .try_get::<Option<i64>, _>("work_item_eligibility_revision")
        .map_err(invalid)?;
    let verdict = row
        .try_get::<Option<&str>, _>("work_item_eligibility")
        .map_err(invalid)?;
    match (revision, verdict) {
        (None, None) => Ok(None),
        (Some(revision), Some(verdict)) => Ok(Some((
            Revision::new(revision).map_err(invalid)?,
            TicketEligibility::parse(verdict).ok_or(TenancyFailure::Internal)?,
        ))),
        _ => Err(TenancyFailure::Internal),
    }
}
