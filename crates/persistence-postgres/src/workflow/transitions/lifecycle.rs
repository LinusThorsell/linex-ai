use super::super::{Scope, Tx, status, task};
use super::{Attribution, commit_transition, locked_facts};
use linex_application::{
    TenancyFailure,
    workflow::{TaskStatus, WorkflowFailure},
};
use linex_domain::{
    DomainEventId, Revision,
    workflow::{HistoryError, TaskLifecycle, WorkflowOrigin, task::TaskInput},
};
use sqlx::postgres::PgRow;

/// Called inside the project lifecycle transaction after its barrier is
/// recorded and while ordinary row visibility still applies.
pub(crate) async fn consume_project_barrier(
    tx: &mut Tx<'_>,
    route: (linex_domain::OrganizationId, linex_domain::ProjectId),
    actor: (linex_domain::UserId, linex_domain::CorrelationId),
    previous_revision: Revision,
    barrier: linex_application::projects::ProjectLifecycleBarrier,
    admin_reason: Option<&str>,
) -> Result<(), TenancyFailure> {
    use TaskLifecycle::{MergeQueued, Queued, RevisionQueued};
    use linex_domain::ProjectCancellation;
    let s = Scope {
        org: route.0,
        project: route.1,
        actor: Some(actor.0),
        correlation: actor.1,
        generation: 0,
        basis: "lifecycle",
    };
    if barrier.cancellation == ProjectCancellation::None {
        return Ok(());
    }
    let input = if barrier.cancellation == ProjectCancellation::All {
        TaskInput::DeleteBarrier
    } else {
        TaskInput::DisableBarrier
    };
    let tasks = project_tasks(tx, s, barrier.cancellation == ProjectCancellation::Queued).await?;
    for id in tasks {
        let row = task(tx, s, id).await.map_err(transition_tenancy_error)?;
        let current = status(&row).map_err(transition_tenancy_error)?;
        let queued = matches!(current.lifecycle, Queued | RevisionQueued | MergeQueued);
        if barrier.cancels(previous_revision, queued) {
            apply_system_transition(
                tx,
                s,
                &row,
                current,
                input,
                WorkflowOrigin::Manager,
                None,
                admin_reason,
            )
            .await?;
        }
    }
    Ok(())
}

pub(crate) async fn suspend_organization(
    tx: &mut Tx<'_>,
    org: linex_domain::OrganizationId,
    admin: linex_application::PlatformAdminContext,
    reason: &linex_domain::AdministrativeReason,
) -> Result<(), TenancyFailure> {
    // The caller holds the organization lock and has rechecked its revision.
    // Take each project lock before its tasks, including when no tasks exist.
    let projects = sqlx::query_scalar::<_, uuid::Uuid>(
        "SELECT id FROM linex.projects WHERE organization_id=$1 AND ordinary_access ORDER BY id FOR UPDATE",
    )
    .bind(org.as_uuid()).fetch_all(&mut **tx).await.map_err(|_| TenancyFailure::Unavailable)?;
    for project in projects {
        let s = Scope {
            org,
            project: linex_domain::ProjectId::from_uuid(project)
                .map_err(|_| TenancyFailure::Internal)?,
            actor: Some(admin.administrator_id()),
            correlation: admin.correlation_id(),
            generation: 0,
            basis: "lifecycle",
        };
        for id in project_tasks(tx, s, false).await? {
            let row = task(tx, s, id).await.map_err(transition_tenancy_error)?;
            let current = status(&row).map_err(transition_tenancy_error)?;
            apply_system_transition(
                tx,
                s,
                &row,
                current,
                TaskInput::SuspendOrganization,
                WorkflowOrigin::Manager,
                None,
                Some(reason.as_str()),
            )
            .await?;
        }
    }
    Ok(())
}

async fn project_tasks(
    tx: &mut Tx<'_>,
    s: Scope,
    queued_only: bool,
) -> Result<Vec<linex_domain::TaskId>, TenancyFailure> {
    let ids = sqlx::query_scalar::<_, uuid::Uuid>(
        "SELECT id FROM linex.tasks WHERE organization_id=$1 AND project_id=$2
         AND lifecycle_state NOT IN ('completed','canceled','failed')
         AND (NOT $3 OR lifecycle_state IN ('queued','revision_queued','merge_queued')) ORDER BY id",
    )
    .bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(queued_only)
    .fetch_all(&mut **tx).await.map_err(|_| TenancyFailure::Unavailable)?;
    ids.into_iter()
        .map(|id| linex_domain::TaskId::from_uuid(id).map_err(|_| TenancyFailure::Internal))
        .collect()
}

/// Consumes a current normalized independent read in the same transaction
/// as the Plane delivery's fenced disposition. Scope comes from the read
/// target already checked under the project lock.
pub(crate) async fn observe_plane(
    tx: &mut Tx<'_>,
    route: linex_application::plane_ingestion::PlaneWorkRoute,
    correlation: linex_domain::CorrelationId,
    task_id: linex_domain::TaskId,
    change: linex_domain::workflow::task::PlaneChange,
) -> Result<(), TenancyFailure> {
    let s = Scope {
        org: route.organization,
        project: route.project,
        actor: None,
        correlation,
        generation: 0,
        basis: "manager",
    };
    let row = task(tx, s, task_id)
        .await
        .map_err(transition_tenancy_error)?;
    let current = status(&row).map_err(transition_tenancy_error)?;
    apply_system_transition(
        tx,
        s,
        &row,
        current,
        TaskInput::Plane(change),
        WorkflowOrigin::Plane,
        Some(route.delivery),
        None,
    )
    .await
}

#[allow(
    clippy::too_many_arguments,
    reason = "all observation attribution is committed with the transition"
)]
async fn apply_system_transition(
    tx: &mut Tx<'_>,
    s: Scope,
    row: &PgRow,
    current: TaskStatus,
    input: TaskInput,
    origin: WorkflowOrigin,
    delivery: Option<DomainEventId>,
    admin_reason: Option<&str>,
) -> Result<(), TenancyFailure> {
    let locked = locked_facts(tx, s, current)
        .await
        .map_err(transition_tenancy_error)?;
    match locked.decide(locked.facts(), input) {
        Ok(transition) => commit_transition(
            tx,
            s,
            row,
            &locked,
            transition,
            Attribution {
                origin,
                command: None,
                delivery,
                admin_reason,
                terminal_summary: None,
            },
            None,
        )
        .await
        .map(|_| ())
        .map_err(transition_tenancy_error),
        Err(linex_domain::workflow::task::TaskRejection::NoOp) => Ok(()),
        Err(error) => Err(transition_tenancy_error(error.into())),
    }
}

fn transition_tenancy_error(error: WorkflowFailure) -> TenancyFailure {
    match error {
        WorkflowFailure::Access(error) => error,
        WorkflowFailure::History(HistoryError::Stale) => TenancyFailure::RevisionConflict,
        _ => TenancyFailure::Internal,
    }
}
