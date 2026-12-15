//! Secret checks in the normal execution and queued transition transactions.
use super::{Scope, Tx, db, internal};
use crate::{connections::context_error, context::enter_merge_settings_read};
use linex_application::workflow::WorkflowFailure;
use linex_domain::{ExecutionId, SettingsRevisionId, TaskId};
use sqlx::Acquire;

pub(super) async fn claim_ready(
    tx: &mut Tx<'_>,
    scope: Scope,
    settings: SettingsRevisionId,
) -> Result<bool, WorkflowFailure> {
    #[cfg(test)]
    if !crate::secrets::schema_present(tx).await? {
        return Ok(true);
    }
    let mut system = tx.begin().await.map_err(db)?;
    enter_merge_settings_read(&mut system, scope.org, scope.correlation)
        .await
        .map_err(context_error)?;
    let ready =
        crate::secrets::settings_ready(&mut system, scope.org, scope.project, settings).await?;
    system.rollback().await.map_err(db)?;
    Ok(ready)
}

pub(super) async fn resolve_pins(
    tx: &mut Tx<'_>,
    scope: Scope,
    settings: SettingsRevisionId,
) -> Result<Vec<i16>, WorkflowFailure> {
    #[cfg(test)]
    if !crate::secrets::schema_present(tx).await? {
        return Ok(Vec::new());
    }
    let mut system = tx.begin().await.map_err(db)?;
    enter_merge_settings_read(&mut system, scope.org, scope.correlation)
        .await
        .map_err(context_error)?;
    if !crate::secrets::settings_ready(&mut system, scope.org, scope.project, settings).await? {
        return Err(WorkflowFailure::PrerequisiteUnavailable);
    }
    let rows = sqlx::query_scalar(
        "SELECT binding_number FROM linex.settings_secret_references
        WHERE organization_id=$1 AND project_id=$2 AND settings_id=$3 ORDER BY binding_number",
    )
    .bind(scope.org.as_uuid())
    .bind(scope.project.as_uuid())
    .bind(settings.as_uuid())
    .fetch_all(&mut *system)
    .await
    .map_err(db)?;
    system.rollback().await.map_err(db)?;
    Ok(rows)
}

pub(super) async fn insert_pins(
    tx: &mut Tx<'_>,
    scope: Scope,
    execution: ExecutionId,
    settings: SettingsRevisionId,
    bindings: &[i16],
) -> Result<(), WorkflowFailure> {
    for number in bindings {
        sqlx::query("INSERT INTO linex.execution_secret_pins
            (organization_id,project_id,execution_id,settings_id,binding_number) VALUES ($1,$2,$3,$4,$5)")
            .bind(scope.org.as_uuid()).bind(scope.project.as_uuid()).bind(execution.as_uuid())
            .bind(settings.as_uuid()).bind(number).execute(&mut **tx).await.map_err(db)?;
    }
    Ok(())
}

pub(super) async fn queued_settings_ready(
    tx: &mut Tx<'_>,
    scope: Scope,
    task: TaskId,
) -> Result<bool, WorkflowFailure> {
    #[cfg(test)]
    if !crate::secrets::schema_present(tx).await? {
        return Ok(true);
    }
    let id = sqlx::query_scalar::<_, uuid::Uuid>("SELECT c.settings_id FROM linex.tasks t
        JOIN linex.settings_secret_context c ON (c.organization_id,c.project_id)=(t.organization_id,t.project_id)
          AND c.settings_number=COALESCE(
              (SELECT i.settings_number FROM linex.task_transition_intents i
                WHERE (i.organization_id,i.project_id,i.task_id)=(t.organization_id,t.project_id,t.id)
                    AND i.kind='prepare_attempt' ORDER BY i.task_revision DESC LIMIT 1),
              t.settings_number)
        WHERE t.organization_id=$1 AND t.project_id=$2 AND t.id=$3")
        .bind(scope.org.as_uuid()).bind(scope.project.as_uuid()).bind(task.as_uuid())
        .fetch_optional(&mut **tx).await.map_err(db)?;
    let Some(id) = id else { return Ok(false) };
    crate::secrets::settings_ready(
        tx,
        scope.org,
        scope.project,
        SettingsRevisionId::from_uuid(id).map_err(internal)?,
    )
    .await
    .map_err(Into::into)
}
