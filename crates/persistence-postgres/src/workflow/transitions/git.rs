use super::super::{PostgresPersistence, Scope, Tx, begin, db, internal, status, task};
use super::{
    Attribution, PreparedAttempt,
    commands::begin_admin,
    commit_transition, locked_facts,
    observations::{begin_observation, project_is_enabled},
};
use linex_application::{
    AuthorizationGrant, BoxFuture, TenancyFailure,
    workflow::{
        TaskStatus, WorkflowFailure,
        transitions::{
            MergeObservation, MergeRequirements, ObservationOutcome, PullRequestObservation,
            TaskMergeRepository, TaskRoute,
        },
    },
};
use linex_domain::{
    DomainEventId, ProviderConnectionId,
    workflow::{
        HistoryError, TaskLifecycle, WorkflowOrigin,
        task::{MergeCheck, TaskInput, TaskRejection},
    },
};
use sqlx::Row;

pub(super) async fn load_pull_request(
    tx: &mut Tx<'_>,
    s: Scope,
    task: TaskStatus,
    prepared: Option<&PreparedAttempt>,
) -> Result<Option<PullRequestObservation>, WorkflowFailure> {
    let Some(prepared) = prepared else {
        return Ok(None);
    };
    let row = sqlx::query(
        "SELECT repository_id,connection_id,pull_request_number,head_sha FROM linex.task_git_observations
         WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND branch_lineage_id=$4
         ORDER BY task_revision DESC LIMIT 1",
    )
    .bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(task.id.as_uuid()).bind(prepared.lineage.as_uuid())
    .fetch_optional(&mut **tx).await.map_err(db)?;
    row.map(|r| {
        let n = u64::try_from(
            r.try_get::<i64, _>("pull_request_number")
                .map_err(internal)?,
        )
        .map_err(internal)?;
        Ok(PullRequestObservation {
            organization: s.org,
            connection: ProviderConnectionId::from_uuid(
                r.try_get("connection_id").map_err(internal)?,
            )
            .map_err(internal)?,
            repository: linex_application::ports::providers::ExternalId::new(
                r.try_get::<String, _>("repository_id").map_err(internal)?,
            )
            .map_err(internal)?,
            lineage: prepared.lineage,
            number: std::num::NonZeroU64::new(n).ok_or(HistoryError::Inconsistent)?,
            head: linex_application::ports::providers::CommitId::new(
                r.try_get::<String, _>("head_sha").map_err(internal)?,
            )
            .map_err(internal)?,
        })
    })
    .transpose()
}

pub(super) fn matches_pull_request(
    current: Option<&PullRequestObservation>,
    observed: &PullRequestObservation,
) -> bool {
    current.is_some_and(|pr| {
        pr.organization == observed.organization
            && pr.connection == observed.connection
            && pr.repository == observed.repository
            && pr.lineage == observed.lineage
            && pr.number == observed.number
    })
}

pub(super) async fn store_pull_request(
    tx: &mut Tx<'_>,
    s: Scope,
    task: TaskStatus,
    observation: &PullRequestObservation,
) -> Result<(), WorkflowFailure> {
    let repo = observation
        .repository
        .as_str()
        .parse::<i64>()
        .map_err(internal)?;
    let selected: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM linex.project_provider_mappings WHERE organization_id=$1
         AND project_id=$2 AND github_connection_id=$3 AND github_repository_id=$4)",
    )
    .bind(s.org.as_uuid())
    .bind(s.project.as_uuid())
    .bind(observation.connection.as_uuid())
    .bind(repo)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if observation.organization != s.org || !selected {
        return Err(WorkflowFailure::Conflict);
    }
    sqlx::query(
        "INSERT INTO linex.task_git_observations
         (organization_id,project_id,task_id,task_revision,branch_lineage_id,connection_id,repository_id,pull_request_number,head_sha)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(task.id.as_uuid()).bind(task.revision.get())
    .bind(observation.lineage.as_uuid()).bind(observation.connection.as_uuid()).bind(observation.repository.as_str())
    .bind(i64::try_from(observation.number.get()).map_err(internal)?).bind(observation.head.as_str()).execute(&mut **tx).await.map_err(db)?;
    Ok(())
}

struct MergeCommand {
    actor: linex_domain::UserId,
    head: String,
    platform: bool,
}

async fn merge_command(
    tx: &mut Tx<'_>,
    route: TaskRoute,
    command: DomainEventId,
) -> Result<MergeCommand, WorkflowFailure> {
    let row = sqlx::query(
        "SELECT actor_user_id,head_sha,authorization_basis FROM linex.task_commands WHERE organization_id=$1 AND project_id=$2
         AND task_id=$3 AND id=$4 AND kind='merge'",
    )
    .bind(route.organization.as_uuid()).bind(route.project.as_uuid()).bind(route.task.as_uuid()).bind(command.as_uuid())
    .fetch_optional(&mut **tx).await.map_err(db)?.ok_or(TenancyFailure::NotFound)?;
    Ok(MergeCommand {
        actor: linex_domain::UserId::from_uuid(row.try_get("actor_user_id").map_err(internal)?)
            .map_err(internal)?,
        head: row.try_get("head_sha").map_err(internal)?,
        platform: row
            .try_get::<&str, _>("authorization_basis")
            .map_err(internal)?
            == "platform_admin",
    })
}

impl TaskMergeRepository for PostgresPersistence {
    fn merge_command_actor(
        &self,
        context: linex_application::TenantContext,
        route: TaskRoute,
        command: DomainEventId,
    ) -> BoxFuture<'_, Result<linex_domain::UserId, WorkflowFailure>> {
        Box::pin(async move {
            if context.organization_id() != route.organization {
                return Err(TenancyFailure::Forbidden.into());
            }
            let mut tx = crate::context::begin_tenant(&self.pool, context)
                .await
                .map_err(crate::connections::context_error)?;
            let actor = merge_command(&mut tx, route, command).await?.actor;
            tx.commit().await.map_err(db)?;
            Ok(actor)
        })
    }

    fn commit_merge_check(
        &self,
        grant: AuthorizationGrant<linex_application::RequestMerge>,
        observation: MergeObservation,
    ) -> BoxFuture<'_, Result<ObservationOutcome, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, scope) = begin(self, grant, true).await?;
            let outcome = merge_check(&mut tx, scope, observation, false, None).await?;
            tx.commit().await.map_err(db)?;
            Ok(outcome)
        })
    }

    fn commit_merge_check_as_admin(
        &self,
        grant: AuthorizationGrant<linex_application::RequestMerge>,
        reason: linex_domain::AdministrativeReason,
        observation: MergeObservation,
    ) -> BoxFuture<'_, Result<ObservationOutcome, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, scope) = begin_admin(self, grant).await?;
            let outcome =
                merge_check(&mut tx, scope, observation, false, Some(reason.as_str())).await?;
            tx.commit().await.map_err(db)?;
            Ok(outcome)
        })
    }

    fn record_merge_denial(
        &self,
        context: linex_application::TenantContext,
        observation: MergeObservation,
    ) -> BoxFuture<'_, Result<ObservationOutcome, WorkflowFailure>> {
        Box::pin(async move {
            let (mut tx, scope) = begin_observation(self, context, observation.route).await?;
            let outcome = merge_check(&mut tx, scope, observation, true, None).await?;
            tx.commit().await.map_err(db)?;
            Ok(outcome)
        })
    }
}

async fn merge_check(
    tx: &mut Tx<'_>,
    s: Scope,
    observation: MergeObservation,
    revoked: bool,
    admin_reason: Option<&str>,
) -> Result<ObservationOutcome, WorkflowFailure> {
    if observation.route.organization != s.org || observation.route.project != s.project {
        return Err(TenancyFailure::Forbidden.into());
    }
    let row = task(tx, s, observation.route.task).await?;
    let current = status(&row)?;
    if current.revision != observation.revision
        || !matches!(
            current.lifecycle,
            TaskLifecycle::MergeQueued | TaskLifecycle::Merging
        )
    {
        return Ok(ObservationOutcome::Stale);
    }
    let issued_command: Option<uuid::Uuid> = sqlx::query_scalar(
        "SELECT command_id FROM linex.task_events WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND revision<=$4 AND reason_code='merge_requested' ORDER BY revision DESC LIMIT 1",
    )
    .bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(current.id.as_uuid()).bind(current.revision.get())
    .fetch_optional(&mut **tx).await.map_err(db)?.flatten();
    if issued_command != Some(observation.command_id.as_uuid()) {
        return Ok(ObservationOutcome::Stale);
    }
    let command = merge_command(tx, observation.route, observation.command_id).await?;
    let locked = locked_facts(tx, s, current).await?;
    if !matches_pull_request(locked.pull_request.as_ref(), &observation.pull_request) {
        return Ok(ObservationOutcome::Stale);
    }
    let input = if revoked {
        TaskInput::MergeAuthorityRevoked
    } else {
        if s.actor != Some(command.actor) || command.platform != admin_reason.is_some() {
            return Err(TenancyFailure::Forbidden.into());
        }
        if command.head == observation.pull_request.head.as_str() {
            TaskInput::MergeRechecked(match observation.requirements {
                MergeRequirements::Satisfied => MergeCheck::CurrentApprovalAndChecks,
                MergeRequirements::Pending => MergeCheck::Pending,
                MergeRequirements::Conflict => MergeCheck::Conflict,
            })
        } else {
            TaskInput::MergeRechecked(MergeCheck::HeadChanged)
        }
    };
    let mut facts = locked.facts();
    facts.prerequisites_current = project_is_enabled(tx, s).await?;
    let transition = match locked.decide(facts, input) {
        Ok(transition) => transition,
        Err(TaskRejection::NoOp) => return Ok(ObservationOutcome::Stale),
        Err(error) => return Err(error.into()),
    };
    let next = commit_transition(
        tx,
        s,
        &row,
        &locked,
        transition,
        Attribution {
            origin: WorkflowOrigin::GitHub,
            command: Some(observation.command_id),
            delivery: None,
            admin_reason,
            terminal_summary: None,
        },
        None,
    )
    .await?;
    if !revoked && command.head != observation.pull_request.head.as_str() {
        store_pull_request(tx, s, next, &observation.pull_request).await?;
    }
    Ok(ObservationOutcome::Applied(next))
}
