use super::super::{
    PostgresPersistence, Scope, Tx, begin, context_error, db, internal,
    jobs::{finish_observed_job, finish_scoped_read, read_current},
    outbox::activate_verified_merge,
    status, task,
};
use super::{
    Attribution, PreparedAttempt,
    commands::begin_admin,
    commit_transition, locked_facts,
    observations::{begin_observation, project_is_enabled},
};
use linex_application::{
    AuthorizationGrant, BoxFuture, TenancyFailure, TenantContext,
    ports::providers::RefName,
    workflow::{
        TaskStatus, WorkflowFailure,
        jobs::{JobCompletion, JobLease, TaskJobKind},
        transitions::{
            MergeJobInput, MergeObservation, MergeRequirements, ObservationOutcome,
            PullRequestObservation, TaskMergeRepository, TaskRoute,
        },
    },
};
use linex_domain::{
    DomainEventId, ProviderConnectionId, Revision,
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

async fn pinned_merge_settings(
    tx: &mut Tx<'_>,
    route: TaskRoute,
) -> Result<(RefName, linex_domain::MergeMethod), WorkflowFailure> {
    sqlx::query(
        "SELECT pg_catalog.set_config('linex.merge_settings_task',$1,true),
                       pg_catalog.set_config('linex.workflow_project',$2,true)",
    )
    .bind(route.task.to_string())
    .bind(route.project.to_string())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let (target, method) =
        sqlx::query_as::<_, (Option<String>, String)>(include_str!("merge_pin.sql"))
            .bind(route.organization.as_uuid())
            .bind(route.project.as_uuid())
            .bind(route.task.as_uuid())
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
    Ok((
        RefName::new(target.ok_or(HistoryError::Inconsistent)?).map_err(internal)?,
        serde_json::from_value(serde_json::Value::String(method)).map_err(internal)?,
    ))
}

impl TaskMergeRepository for PostgresPersistence {
    fn merge_job_input(
        &self,
        context: TenantContext,
        lease: JobLease,
    ) -> BoxFuture<'_, Result<Option<MergeJobInput>, WorkflowFailure>> {
        Box::pin(async move {
            let Some(job) =
                read_current(self, context, lease, Some(TaskJobKind::VerifyMerge)).await?
            else {
                return Ok(None);
            };
            let (mut tx, scope) = begin_observation(self, context, job.task).await?;
            let current = status(&task(&mut tx, scope, job.task.task).await?)?;
            if current.revision != job.issuing_revision
                || current.lifecycle != TaskLifecycle::MergeQueued
            {
                return Ok(None);
            }
            let locked = locked_facts(&mut tx, scope, current).await?;
            let pull_request = locked.pull_request.ok_or(HistoryError::Inconsistent)?;
            let command_id = issued_merge_command(&mut tx, job.task, current)
                .await?
                .ok_or(HistoryError::Inconsistent)?;
            let (target, method) = pinned_merge_settings(&mut tx, job.task).await?;
            finish_scoped_read(
                tx,
                context,
                lease,
                Some(MergeJobInput {
                    target,
                    method,
                    route: job.task,
                    revision: current.revision,
                    command_id,
                    pull_request,
                }),
            )
            .await
        })
    }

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
        lease: Option<JobLease>,
    ) -> BoxFuture<'_, Result<ObservationOutcome, WorkflowFailure>> {
        Box::pin(async move {
            if !current_merge_job(self, lease, &observation).await? {
                return Ok(ObservationOutcome::Stale);
            }
            let (mut tx, scope) = begin(self, grant, true).await?;
            let route = observation.route;
            let outcome = merge_check(
                &mut tx,
                scope,
                observation,
                MergeAuthority::Current(grant),
                None,
            )
            .await?;
            if let (Some(_), ObservationOutcome::Applied(status)) = (lease, outcome)
                && status.lifecycle == TaskLifecycle::Merging
            {
                activate_verified_merge(&mut tx, route, status.revision).await?;
            }
            commit_checked_job(tx, lease, outcome).await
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
            let outcome = merge_check(
                &mut tx,
                scope,
                observation,
                MergeAuthority::Current(grant),
                Some(reason.as_str()),
            )
            .await?;
            tx.commit().await.map_err(db)?;
            Ok(outcome)
        })
    }

    fn record_merge_denial(
        &self,
        context: linex_application::TenantContext,
        observation: MergeObservation,
        lease: Option<JobLease>,
    ) -> BoxFuture<'_, Result<ObservationOutcome, WorkflowFailure>> {
        Box::pin(async move {
            if !current_merge_job(self, lease, &observation).await? {
                return Ok(ObservationOutcome::Stale);
            }
            let (mut tx, scope) = begin_observation(self, context, observation.route).await?;
            let outcome =
                merge_check(&mut tx, scope, observation, MergeAuthority::Revoked, None).await?;
            commit_checked_job(tx, lease, outcome).await
        })
    }
}

async fn current_merge_job(
    p: &PostgresPersistence,
    lease: Option<JobLease>,
    observation: &MergeObservation,
) -> Result<bool, WorkflowFailure> {
    let Some(lease) = lease else { return Ok(true) };
    let Some(job) = read_current(
        p,
        lease.route.manager_context(),
        lease,
        Some(TaskJobKind::VerifyMerge),
    )
    .await?
    else {
        return Ok(false);
    };
    Ok(job.task == observation.route && job.issuing_revision == observation.revision)
}

async fn commit_checked_job(
    tx: Tx<'_>,
    lease: Option<JobLease>,
    outcome: ObservationOutcome,
) -> Result<ObservationOutcome, WorkflowFailure> {
    let Some(lease) = lease else {
        tx.commit().await.map_err(db)?;
        return Ok(outcome);
    };
    let context = lease.route.manager_context();
    let ObservationOutcome::Applied(status) = outcome else {
        return Ok(finish_scoped_read(tx, context, lease, Some(outcome))
            .await?
            .unwrap_or(ObservationOutcome::Stale));
    };
    if finish_observed_job(tx, context, lease, JobCompletion::Applied(status.revision)).await?
        == JobCompletion::Applied(status.revision)
    {
        Ok(outcome)
    } else {
        Ok(ObservationOutcome::Stale)
    }
}

async fn issued_merge_command(
    tx: &mut Tx<'_>,
    route: TaskRoute,
    current: TaskStatus,
) -> Result<Option<DomainEventId>, WorkflowFailure> {
    sqlx::query_scalar::<_, Option<uuid::Uuid>>(
        "SELECT command_id FROM linex.task_events WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND revision<=$4 AND reason_code='merge_requested' ORDER BY revision DESC LIMIT 1",
    ).bind(route.organization.as_uuid()).bind(route.project.as_uuid()).bind(current.id.as_uuid()).bind(current.revision.get())
    .fetch_optional(&mut **tx).await.map_err(db)?.flatten().map(DomainEventId::from_uuid).transpose().map_err(internal)
}

pub(in crate::workflow) async fn merge_effect_state(
    tx: &mut Tx<'_>,
    scope: Scope,
    route: TaskRoute,
    revision: Revision,
    observation_revision: i64,
) -> Result<Option<MergeJobInput>, WorkflowFailure> {
    if (scope.org, scope.project) != (route.organization, route.project) {
        return Err(TenancyFailure::Forbidden.into());
    }
    let current = status(&task(tx, scope, route.task).await?)?;
    if current.revision != revision || current.lifecycle != TaskLifecycle::Merging {
        return Ok(None);
    }
    let locked = locked_facts(tx, scope, current).await?;
    let pull_request = locked.pull_request.ok_or(HistoryError::Inconsistent)?;
    let exact: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM linex.task_git_observations
         WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND task_revision=$4
         AND connection_id=$5 AND repository_id=$6 AND branch_lineage_id=$7
         AND pull_request_number=$8 AND head_sha=$9)",
    )
    .bind(route.organization.as_uuid())
    .bind(route.project.as_uuid())
    .bind(route.task.as_uuid())
    .bind(observation_revision)
    .bind(pull_request.connection.as_uuid())
    .bind(pull_request.repository.as_str())
    .bind(pull_request.lineage.as_uuid())
    .bind(i64::try_from(pull_request.number.get()).map_err(internal)?)
    .bind(pull_request.head.as_str())
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if !exact {
        return Ok(None);
    }
    let command_id = issued_merge_command(tx, route, current)
        .await?
        .ok_or(HistoryError::Inconsistent)?;
    let (target, method) = pinned_merge_settings(tx, route).await?;
    Ok(Some(MergeJobInput {
        target,
        method,
        route,
        revision,
        command_id,
        pull_request,
    }))
}

pub(in crate::workflow) async fn authorize_effect_send(
    tx: &mut Tx<'_>,
    scope: Scope,
    current: MergeJobInput,
    observed: &MergeObservation,
) -> Result<bool, WorkflowFailure> {
    if current.command_id != observed.command_id
        || current.route != observed.route
        || current.revision != observed.revision
        || current.target != observed.target
        || observed.requirements != MergeRequirements::Satisfied
        || current.pull_request.head != observed.pull_request.head
        || !matches_pull_request(Some(&current.pull_request), &observed.pull_request)
    {
        return Ok(false);
    }
    let command = merge_command(tx, current.route, current.command_id).await?;
    if scope.actor != Some(command.actor) || command.platform {
        return Err(TenancyFailure::Forbidden.into());
    }
    if command.head != current.pull_request.head.as_str() {
        return Ok(false);
    }
    let expected = current
        .pull_request
        .repository
        .as_str()
        .parse::<i64>()
        .map_err(internal)?;
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM linex.projects p
         JOIN linex.project_task_git_bindings b ON (b.organization_id,b.project_id,b.setup_number)=(p.organization_id,p.id,p.latest_setup_number)
         JOIN linex.project_provider_mappings m ON (m.organization_id,m.project_id)=(p.organization_id,p.id)
          WHERE p.organization_id=$1 AND p.id=$2 AND p.ordinary_access AND p.lifecycle_state='enabled'
            AND NOT b.invalidated AND (b.github_connection_id,b.github_repository_id)=($3,$4)
            AND (m.github_connection_id,m.github_repository_id)=($3,$4))",
    ).bind(scope.org.as_uuid()).bind(scope.project.as_uuid())
    .bind(current.pull_request.connection.as_uuid()).bind(expected).fetch_one(&mut **tx).await.map_err(db)
}

pub(in crate::workflow) async fn deny_effect_send(
    tx: &mut Tx<'_>,
    scope: Scope,
    observation: MergeObservation,
) -> Result<ObservationOutcome, WorkflowFailure> {
    merge_check(tx, scope, observation, MergeAuthority::Revoked, None).await
}

pub(in crate::workflow) async fn invalidate_merge_head(
    tx: &mut Tx<'_>,
    scope: Scope,
    current: MergeJobInput,
    observed: MergeObservation,
) -> Result<ObservationOutcome, WorkflowFailure> {
    if current.command_id != observed.command_id
        || current.route != observed.route
        || current.revision != observed.revision
        || current.pull_request.head == observed.pull_request.head
        || !matches_pull_request(Some(&current.pull_request), &observed.pull_request)
    {
        return Ok(ObservationOutcome::Stale);
    }
    merge_check(tx, scope, observed, MergeAuthority::HeadInvalidation, None).await
}

enum MergeAuthority {
    Current(AuthorizationGrant<linex_application::RequestMerge>),
    Revoked,
    HeadInvalidation,
}

async fn merge_check(
    tx: &mut Tx<'_>,
    s: Scope,
    observation: MergeObservation,
    authority: MergeAuthority,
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
    let issued_command = issued_merge_command(tx, observation.route, current).await?;
    if issued_command != Some(observation.command_id) {
        return Ok(ObservationOutcome::Stale);
    }
    let command = merge_command(tx, observation.route, observation.command_id).await?;
    let locked = locked_facts(tx, s, current).await?;
    if !matches_pull_request(locked.pull_request.as_ref(), &observation.pull_request) {
        return Ok(ObservationOutcome::Stale);
    }
    let head_changed = command.head != observation.pull_request.head.as_str();
    let input = match authority {
        MergeAuthority::Revoked => TaskInput::MergeAuthorityRevoked,
        MergeAuthority::HeadInvalidation if head_changed => {
            TaskInput::MergeRechecked(MergeCheck::HeadChanged)
        }
        MergeAuthority::HeadInvalidation => return Ok(ObservationOutcome::Stale),
        MergeAuthority::Current(grant) => {
            if s.actor != Some(command.actor) || command.platform != admin_reason.is_some() {
                return Err(TenancyFailure::Forbidden.into());
            }
            if head_changed {
                TaskInput::MergeRechecked(MergeCheck::HeadChanged)
            } else {
                if observation.requirements == MergeRequirements::Satisfied {
                    crate::context::enter_merge_settings_read(tx, s.org, s.correlation)
                        .await
                        .map_err(context_error)?;
                    let (target, _) = pinned_merge_settings(tx, observation.route).await?;
                    crate::context::restore_project_context(tx, grant)
                        .await
                        .map_err(context_error)?;
                    if target != observation.target {
                        return Ok(ObservationOutcome::Stale);
                    }
                }
                TaskInput::MergeRechecked(match observation.requirements {
                    MergeRequirements::Satisfied => MergeCheck::CurrentApprovalAndChecks,
                    MergeRequirements::Pending => MergeCheck::Pending,
                    MergeRequirements::Conflict => MergeCheck::Conflict,
                })
            }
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
    if head_changed && !matches!(authority, MergeAuthority::Revoked) {
        store_pull_request(tx, s, next, &observation.pull_request).await?;
    }
    Ok(ObservationOutcome::Applied(next))
}
