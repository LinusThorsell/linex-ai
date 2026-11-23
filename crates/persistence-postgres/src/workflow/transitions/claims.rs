use super::super::{PostgresPersistence, Scope, Tx, begin, db, internal};
use super::observations::begin_observation;
use linex_application::{
    TenancyFailure,
    workflow::{
        WorkflowFailure,
        transitions::{TaskCommandCapability, TaskRoute},
    },
};
use linex_domain::{DomainEventId, Revision, workflow::TaskCommandKind};
use sqlx::Row;

struct PreparedActor {
    actor: linex_domain::UserId,
    command: DomainEventId,
    kind: TaskCommandKind,
    is_admin: bool,
}

async fn prepared_actor(
    repository: &PostgresPersistence,
    context: linex_application::TenantContext,
    route: TaskRoute,
    expected_revision: Revision,
) -> Result<Option<PreparedActor>, WorkflowFailure> {
    if route.organization != context.organization_id() {
        return Err(TenancyFailure::Forbidden.into());
    }
    let mut tx = crate::context::begin_tenant(&repository.pool, context)
        .await
        .map_err(crate::connections::context_error)?;
    let row = sqlx::query(
        "SELECT c.id,c.actor_user_id,c.kind,c.authorization_basis
         FROM linex.tasks t
         JOIN LATERAL (
             SELECT i.task_revision FROM linex.task_transition_intents i
             WHERE (i.organization_id,i.project_id,i.task_id)=(t.organization_id,t.project_id,t.id)
               AND i.kind='prepare_attempt'
             ORDER BY i.task_revision DESC LIMIT 1
         ) i ON true
         JOIN linex.task_events e ON (e.organization_id,e.project_id,e.task_id,e.revision)=
              (t.organization_id,t.project_id,t.id,i.task_revision)
         JOIN linex.task_commands c ON (c.organization_id,c.project_id,c.task_id,c.id)=
              (e.organization_id,e.project_id,e.task_id,e.command_id)
         WHERE t.organization_id=$1 AND t.project_id=$2 AND t.id=$3 AND t.revision=$4",
    )
    .bind(route.organization.as_uuid())
    .bind(route.project.as_uuid())
    .bind(route.task.as_uuid())
    .bind(expected_revision.get())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?;
    tx.commit().await.map_err(db)?;
    row.map(|r| {
        Ok(PreparedActor {
            actor: linex_domain::UserId::from_uuid(r.try_get("actor_user_id").map_err(internal)?)
                .map_err(internal)?,
            command: DomainEventId::from_uuid(r.try_get("id").map_err(internal)?)
                .map_err(internal)?,
            kind: TaskCommandKind::parse(r.try_get("kind").map_err(internal)?)?,
            is_admin: r
                .try_get::<&str, _>("authorization_basis")
                .map_err(internal)?
                == "platform_admin",
        })
    })
    .transpose()
}

pub(in crate::workflow) async fn begin_claim(
    repository: &PostgresPersistence,
    context: linex_application::TenantContext,
    route: TaskRoute,
    revision: Revision,
) -> Result<(Tx<'_>, Scope, Option<DomainEventId>), WorkflowFailure> {
    use linex_application::{
        CancelTask, RequestMerge, RestartTask, RetryTask, StartTask, SteerTask,
    };
    let Some(provenance) = prepared_actor(repository, context, route, revision).await? else {
        let (tx, scope) = begin_observation(repository, context, route).await?;
        return Ok((tx, scope, None));
    };
    if provenance.is_admin {
        // An ordinary dispatcher has no platform allowlist proof. A separate
        // scoped administrative claim supplies the current capability.
        return Err(TenancyFailure::Forbidden.into());
    }
    let authenticated = linex_application::AuthenticatedUserContext::from_authenticated_session(
        provenance.actor,
        context.correlation_id(),
    );
    let current = match provenance.kind {
        TaskCommandKind::Continue => {
            begin_claim_for::<StartTask>(repository, authenticated, route).await
        }
        TaskCommandKind::Steer => {
            begin_claim_for::<SteerTask>(repository, authenticated, route).await
        }
        TaskCommandKind::Retry => {
            begin_claim_for::<RetryTask>(repository, authenticated, route).await
        }
        TaskCommandKind::Restart => {
            begin_claim_for::<RestartTask>(repository, authenticated, route).await
        }
        TaskCommandKind::Merge => {
            begin_claim_for::<RequestMerge>(repository, authenticated, route).await
        }
        TaskCommandKind::Cancel => {
            begin_claim_for::<CancelTask>(repository, authenticated, route).await
        }
    };
    match current {
        Ok((tx, scope)) => Ok((tx, scope, None)),
        Err(WorkflowFailure::Access(TenancyFailure::Forbidden | TenancyFailure::NotFound)) => {
            let (tx, scope) = begin_observation(repository, context, route).await?;
            Ok((tx, scope, Some(provenance.command)))
        }
        Err(error) => Err(error),
    }
}

async fn begin_claim_for<C: TaskCommandCapability + linex_application::ProjectCapability>(
    repository: &PostgresPersistence,
    authenticated: linex_application::AuthenticatedUserContext,
    route: TaskRoute,
) -> Result<(Tx<'_>, Scope), WorkflowFailure> {
    let grant =
        linex_application::authorize_project::<C>(repository, authenticated, route.project).await?;
    if grant.scope().organization_id() != route.organization {
        return Err(TenancyFailure::Forbidden.into());
    }
    begin(repository, grant, true).await
}
