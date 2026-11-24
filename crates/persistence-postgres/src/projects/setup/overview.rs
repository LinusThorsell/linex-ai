use super::{
    failure,
    operations::{current, matches_binding, operation},
    webhook::metadata,
};
use crate::{
    PostgresPersistence,
    projects::{Access, Tx, begin, load, summary},
};
use linex_application::{
    TenancyFailure,
    ports::providers::{
        ExternalId, Resource, ResourceScope, TicketLabel, TicketLabelName, TicketState,
        TicketStateGroup,
    },
    project_setup::{
        SetupObservation, observation_is_current,
        plane::PlaneSetupResult,
        service::{SetupOperationState, SetupOverview},
        validate_plane_setup,
    },
};
use linex_domain::{OrganizationId, ProjectId, Revision, UtcTimestamp};
use serde::Deserialize;
use sqlx::Row;
fn db(_: sqlx::Error) -> TenancyFailure {
    TenancyFailure::Unavailable
}
fn invalid<T>(_: T) -> TenancyFailure {
    TenancyFailure::Internal
}
#[derive(Deserialize)]
struct Label {
    id: String,
    name: String,
}
#[derive(Deserialize)]
struct State {
    id: String,
    name: String,
    group: String,
}
fn resource(scope: &ResourceScope, id: String) -> Result<Resource, TenancyFailure> {
    Ok(Resource {
        scope: scope.clone(),
        id: ExternalId::new(id).map_err(invalid)?,
    })
}
fn names(value: &str) -> Result<Vec<TicketLabelName>, TenancyFailure> {
    serde_json::from_str::<Vec<String>>(value)
        .map_err(invalid)?
        .into_iter()
        .map(|name| TicketLabelName::new(name).map_err(invalid))
        .collect()
}
pub(crate) fn decode_catalog(
    stored: &sqlx::postgres::PgRow,
    scope: &ResourceScope,
) -> Result<(Vec<TicketLabel>, Vec<TicketState>), TenancyFailure> {
    let labels: Vec<Label> =
        serde_json::from_str(&stored.try_get::<String, _>("labels").map_err(invalid)?)
            .map_err(invalid)?;
    let labels = labels
        .into_iter()
        .map(|v| {
            Ok::<_, TenancyFailure>(TicketLabel {
                resource: resource(scope, v.id)?,
                name: TicketLabelName::new(v.name).map_err(invalid)?,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let states: Vec<State> =
        serde_json::from_str(&stored.try_get::<String, _>("states").map_err(invalid)?)
            .map_err(invalid)?;
    let states = states
        .into_iter()
        .map(|v| {
            Ok::<_, TenancyFailure>(TicketState {
                resource: resource(scope, v.id)?,
                name: TicketLabelName::new(v.name).map_err(invalid)?,
                group: match v.group.as_str() {
                    "backlog" => TicketStateGroup::Backlog,
                    "unstarted" => TicketStateGroup::Unstarted,
                    "started" => TicketStateGroup::Started,
                    "completed" => TicketStateGroup::Completed,
                    "canceled" => TicketStateGroup::Canceled,
                    _ => return Err(invalid(())),
                },
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((labels, states))
}
pub(crate) async fn overview(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    project: ProjectId,
    revision: Revision,
    ingestion_available: bool,
) -> Result<SetupOverview, TenancyFailure> {
    let webhook = metadata(tx, org, project, revision).await?;
    let latest=sqlx::query("SELECT *,clock_timestamp() AS observed_now FROM linex.project_setup_operations WHERE organization_id=$1 AND project_id=$2 ORDER BY number DESC LIMIT 1")
        .bind(org.as_uuid()).bind(project.as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?;
    let mut result = SetupOverview {
        ingestion_available,
        webhook,
        latest_operation: latest.as_ref().map(operation).transpose()?,
        observed_at: None,
        observation_current: false,
        plane: None,
        github: None,
        github_error: None,
    };
    let Some(latest) = latest else {
        return Ok(result);
    };
    if result
        .latest_operation
        .as_ref()
        .is_none_or(|op| op.state != SetupOperationState::Succeeded)
    {
        return Ok(result);
    }
    let operation_id: uuid::Uuid = latest.try_get("id").map_err(invalid)?;
    let stored=sqlx::query("SELECT observed_at,labels::text,states::text,manual_labels::text,uncertain_labels::text,github::text,github_error FROM linex.project_setup_observations WHERE organization_id=$1 AND project_id=$2 AND operation_id=$3")
        .bind(org.as_uuid()).bind(project.as_uuid()).bind(operation_id).fetch_optional(&mut **tx).await.map_err(db)?;
    let Some(stored) = stored else {
        return Err(TenancyFailure::Internal);
    };
    let observed_at =
        UtcTimestamp::from_offset_datetime(stored.try_get("observed_at").map_err(invalid)?)
            .map_err(invalid)?;
    result.observed_at = Some(observed_at);
    let (binding, head) = match current(tx, org, project).await {
        Ok(value) => value,
        Err(
            TenancyFailure::InvalidInput
            | TenancyFailure::NotFound
            | TenancyFailure::OrganizationSuspended,
        ) => return Ok(result),
        Err(error) => return Err(error),
    };
    if !matches_binding(&latest, &binding)? {
        return Ok(result);
    }
    let (labels, states) = decode_catalog(&stored, &binding.plane_scope)?;
    let validation = validate_plane_setup(
        &binding.plane_scope,
        &head.effective.trigger_label,
        head.effective.in_progress_state.as_deref(),
        head.effective.done_state.as_deref(),
        &labels,
        &states,
    )
    .map_err(invalid)?;
    let now = UtcTimestamp::from_offset_datetime(latest.try_get("observed_now").map_err(invalid)?)
        .map_err(invalid)?;
    result.github = super::git::decode(stored.try_get("github").map_err(invalid)?)?;
    result.github_error =
        super::git::decode_error(stored.try_get("github_error").map_err(invalid)?)?;
    result.observation_current = observation_is_current(
        &SetupObservation {
            binding: binding.clone(),
            observed_at,
            plane: validation.clone(),
        },
        &binding,
        now,
    );
    result.plane = Some(PlaneSetupResult {
        validation,
        labels,
        states,
        manual_labels: names(
            &stored
                .try_get::<String, _>("manual_labels")
                .map_err(invalid)?,
        )?,
        uncertain_labels: names(
            &stored
                .try_get::<String, _>("uncertain_labels")
                .map_err(invalid)?,
        )?,
    });
    Ok(result)
}
impl PostgresPersistence {
    pub(super) async fn setup_overview(
        &self,
        a: Access,
        project: ProjectId,
    ) -> Result<SetupOverview, TenancyFailure> {
        let org = a.org().map_err(failure)?;
        let mut tx = begin(self, &a, Some(project), false)
            .await
            .map_err(failure)?;
        let project_summary =
            summary(&load(&mut tx, org, project).await.map_err(failure)?).map_err(failure)?;
        let result = overview(
            &mut tx,
            org,
            project,
            project_summary.revision,
            self.plane_ingestion_available,
        )
        .await?;
        tx.commit().await.map_err(db)?;
        Ok(result)
    }
}

/// Resolves an already verified label identity through matching immutable
/// settings and Plane authority. Used for existing work only, including after
/// a lifecycle revision invalidates readiness to create a new task.
pub(crate) async fn observed_trigger_for_existing_task(
    tx: &mut Tx<'_>,
    binding: &linex_application::project_setup::SetupBinding,
    label: &str,
) -> Result<Option<ExternalId>, TenancyFailure> {
    let observation = sqlx::query(
        "SELECT o.labels::text,o.states::text
         FROM linex.project_setup_operations s JOIN linex.project_setup_observations o
           ON (o.organization_id,o.project_id,o.operation_id)=(s.organization_id,s.project_id,s.id)
         WHERE s.organization_id=$1 AND s.project_id=$2 AND s.settings_id=$3 AND s.state='succeeded'
           AND s.plane_connection_id=$4 AND s.plane_connection_revision=$5 AND s.plane_credential_version=$6
         ORDER BY s.number DESC LIMIT 1",
    )
    .bind(binding.organization_id.as_uuid()).bind(binding.project_id.as_uuid())
    .bind(binding.settings_id.as_uuid()).bind(binding.plane_connection_id.as_uuid())
    .bind(binding.plane_connection_revision.get()).bind(binding.plane_credential_version.as_uuid())
    .fetch_optional(&mut **tx).await.map_err(db)?;
    let Some(observation) = observation else {
        return Ok(None);
    };
    let (labels, _) = decode_catalog(&observation, &binding.plane_scope)?;
    let mut matching = labels
        .into_iter()
        .filter(|candidate| candidate.name.as_str() == label);
    let id = matching.next().map(|candidate| candidate.resource.id);
    Ok(if matching.next().is_none() { id } else { None })
}
