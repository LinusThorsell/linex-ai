//! Project persistence mechanics. Policy and lifecycle decisions live in Rust.
pub(crate) mod choices;
mod selections;
pub(crate) mod settings;
pub(crate) mod setup;
use crate::{
    PostgresPersistence,
    authorization::increment_generation,
    connections::context_error,
    context::{begin_active_tenant, begin_member, begin_platform},
};
use linex_application::{
    AuthorizationBasis, AuthorizationGrant, BoxFuture, ConfigureProjectSettings,
    OrganizationMemberContext, OrganizationOwnerContext, Page, PlatformAdminContext, PlatformScope,
    TenancyFailure,
    projects::{
        CreateProjectCommand, EditProjectCommand, PlatformProjectRepository, ProjectChoiceKind,
        ProjectChoicePosition, ProjectConfiguration, ProjectCreation, ProjectFailure,
        ProjectMappings, ProjectPagePosition, ProjectProviderChoice, ProjectReadinessBlocker,
        ProjectRepository, ProjectSummary, ProjectWorkInterlock, RecoverableProject,
        TransitionProjectCommand, project_readiness, require_project_manager,
    },
};
use linex_domain::{
    AdministrativeReason, AuditEventId, ConnectionOperationId, CorrelationId, MembershipId,
    OrganizationId, ProjectCancellation, ProjectId, ProjectLifecycle, ProjectName,
    ProjectPolicyError, ProjectRole, ProjectTransition, ProviderConnectionId, Revision, UserId,
    UtcTimestamp, decide_project_transition, guard_project_remap,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};

pub(crate) const PROJECT_PAGE_QUERY: &str = "SELECT id,organization_id,display_name,lifecycle_state,revision,created_at,updated_at FROM linex.projects WHERE organization_id=$1 AND lifecycle_state<>'deleting' AND ($2::uuid IS NULL OR id>$2) ORDER BY id LIMIT $3";

type Tx<'a> = Transaction<'a, Postgres>;
#[allow(
    clippy::needless_pass_by_value,
    reason = "map_err consumes the SQLx diagnostic without exposing it"
)]
fn db(error: sqlx::Error) -> ProjectFailure {
    if error
        .as_database_error()
        .is_some_and(|e| e.constraint() == Some("project_provider_mappings_enabled_plane"))
    {
        ProjectFailure::PlaneTupleInUse
    } else {
        TenancyFailure::Unavailable.into()
    }
}
fn internal<T>(_: T) -> ProjectFailure {
    TenancyFailure::Internal.into()
}
fn ts(row: &PgRow, key: &str) -> Result<UtcTimestamp, ProjectFailure> {
    UtcTimestamp::from_offset_datetime(row.try_get(key).map_err(internal)?).map_err(internal)
}
fn optional_ts(row: &PgRow, key: &str) -> Result<Option<UtcTimestamp>, ProjectFailure> {
    row.try_get::<Option<time::OffsetDateTime>, _>(key)
        .map_err(internal)?
        .map(UtcTimestamp::from_offset_datetime)
        .transpose()
        .map_err(internal)
}
fn lifecycle(value: &str) -> Result<ProjectLifecycle, ProjectFailure> {
    match value {
        "draft" => Ok(ProjectLifecycle::Draft),
        "enabled" => Ok(ProjectLifecycle::Enabled),
        "disabled" => Ok(ProjectLifecycle::Disabled),
        "deleting" => Ok(ProjectLifecycle::Deleting),
        _ => Err(internal(())),
    }
}
fn summary(row: &PgRow) -> Result<ProjectSummary, ProjectFailure> {
    Ok(ProjectSummary {
        id: ProjectId::from_uuid(row.try_get("id").map_err(internal)?).map_err(internal)?,
        organization_id: OrganizationId::from_uuid(
            row.try_get("organization_id").map_err(internal)?,
        )
        .map_err(internal)?,
        name: ProjectName::new(row.try_get("display_name").map_err(internal)?)?,
        lifecycle: lifecycle(row.try_get("lifecycle_state").map_err(internal)?)?,
        revision: Revision::new(row.try_get("revision").map_err(internal)?).map_err(internal)?,
        created_at: ts(row, "created_at")?,
        updated_at: ts(row, "updated_at")?,
    })
}
fn recoverable(row: &PgRow) -> Result<RecoverableProject, ProjectFailure> {
    let project = summary(row)?;
    if project.lifecycle != ProjectLifecycle::Deleting {
        return Err(TenancyFailure::NotFound.into());
    }
    Ok(RecoverableProject {
        id: project.id,
        name: project.name,
        revision: project.revision,
        deleted_at: ts(row, "deleted_at")?,
        recovery_deadline: ts(row, "recovery_deadline")?,
    })
}

#[derive(Clone)]
enum Access {
    Member(OrganizationMemberContext),
    Owner(OrganizationOwnerContext),
    Configure(AuthorizationGrant<ConfigureProjectSettings>),
    Admin(PlatformAdminContext, AdministrativeReason),
}
impl Access {
    fn org(&self) -> Result<OrganizationId, ProjectFailure> {
        Ok(match self {
            Self::Member(m) => m.organization_id(),
            Self::Owner(o) => o.organization_id(),
            Self::Configure(g) => g.scope().organization_id(),
            Self::Admin(a, _) => match a.scope() {
                PlatformScope::Organization(o) => o,
                PlatformScope::Global => return Err(TenancyFailure::Forbidden.into()),
            },
        })
    }
    fn actor(&self) -> UserId {
        match self {
            Self::Member(m) => m.user_id(),
            Self::Owner(o) => o.user_id(),
            Self::Configure(g) => g.actor_user_id(),
            Self::Admin(a, _) => a.administrator_id(),
        }
    }
    fn correlation(&self) -> CorrelationId {
        match self {
            Self::Member(m) => m.correlation_id(),
            Self::Owner(o) => o.correlation_id(),
            Self::Configure(g) => g.correlation_id(),
            Self::Admin(a, _) => a.correlation_id(),
        }
    }
    fn reason(&self) -> Option<&AdministrativeReason> {
        match self {
            Self::Admin(_, reason) => Some(reason),
            _ => None,
        }
    }
    fn membership(&self) -> Option<MembershipId> {
        match self {
            Self::Member(m) => Some(m.membership_id()),
            Self::Owner(o) => Some(o.membership_id()),
            Self::Configure(g) => match g.basis() {
                AuthorizationBasis::OrganizationOwner { membership_id, .. }
                | AuthorizationBasis::ProjectRoleAssignment { membership_id, .. } => {
                    Some(membership_id)
                }
                AuthorizationBasis::PlatformAdministrator => None,
            },
            Self::Admin(..) => None,
        }
    }
    fn admin(&self) -> bool {
        matches!(self, Self::Admin(..))
    }
}

async fn begin<'a>(
    p: &'a PostgresPersistence,
    a: &Access,
    project: Option<ProjectId>,
    recovery: bool,
) -> Result<Tx<'a>, ProjectFailure> {
    let org = a.org()?;
    let mut tx = match a {
        Access::Member(m) => begin_member(&p.pool, *m).await,
        Access::Owner(o) => begin_member(&p.pool, o.member()).await,
        Access::Configure(g) => {
            if g.platform_context().is_some() || g.scope().project_id() != project {
                return Err(TenancyFailure::Forbidden.into());
            }
            begin_active_tenant(&p.pool, g.tenant_context()).await
        }
        Access::Admin(admin, _) => begin_platform(&p.pool, *admin).await,
    }
    .map_err(context_error)?;
    let state = sqlx::query_scalar::<_, String>(
        "SELECT lifecycle_state FROM linex.organizations WHERE id=$1 FOR UPDATE",
    )
    .bind(org.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(TenancyFailure::NotFound)?;
    if state != "active" && !a.admin() {
        return Err(TenancyFailure::OrganizationSuspended.into());
    }
    if !a.admin() {
        let row=sqlx::query("SELECT id,role FROM linex.organization_memberships WHERE organization_id=$1 AND user_id=$2 AND id=$3").bind(org.as_uuid()).bind(a.actor().as_uuid()).bind(a.membership().map(MembershipId::as_uuid)).fetch_optional(&mut *tx).await.map_err(db)?.ok_or(TenancyFailure::Forbidden)?;
        let role: String = row.try_get("role").map_err(internal)?;
        let project_role = if let Some(id) = project {
            let value=sqlx::query_scalar::<_,String>("SELECT a.role FROM linex.project_role_assignments a WHERE a.organization_id=$1 AND a.project_id=$2 AND a.organization_membership_id=$3")
                .bind(org.as_uuid()).bind(id.as_uuid()).bind(a.membership().map(MembershipId::as_uuid)).fetch_optional(&mut *tx).await.map_err(db)?;
            match value.as_deref() {
                Some("operator") => Some(ProjectRole::Operator),
                Some("developer") => Some(ProjectRole::Developer),
                Some("viewer") => Some(ProjectRole::Viewer),
                None => None,
                _ => return Err(internal(())),
            }
        } else {
            None
        };
        if !matches!(a, Access::Member(_)) {
            require_project_manager(role == "owner", project_role, matches!(a, Access::Owner(_)))?;
        }
    }
    if let Some(id) = project {
        sqlx::query("SELECT pg_catalog.set_config('linex.project_configuration_id',$1,true),pg_catalog.set_config('linex.project_recovery_id',$2,true)")
            .bind(id.to_string()).bind(if recovery { id.to_string() } else { String::new() }).execute(&mut *tx).await.map_err(db)?;
    }
    if a.admin() {
        crate::tenancy::append_audit(
            &mut tx,
            a.actor(),
            "platform_organization",
            Some(org),
            "project.admin_access",
            "organization",
            Some(org.as_uuid()),
            None,
            None,
            a.reason(),
            a.correlation(),
        )
        .await?;
    }
    Ok(tx)
}
async fn load(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    id: ProjectId,
) -> Result<PgRow, ProjectFailure> {
    sqlx::query("SELECT id,organization_id,display_name,lifecycle_state,revision,created_at,updated_at,deleted_at,recovery_deadline,grant_generation FROM linex.projects WHERE organization_id=$1 AND id=$2 FOR UPDATE")
        .bind(org.as_uuid()).bind(id.as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?.ok_or_else(||TenancyFailure::NotFound.into())
}
async fn audit(
    tx: &mut Tx<'_>,
    a: &Access,
    id: ProjectId,
    action: &'static str,
    before: Option<serde_json::Value>,
    after: Option<serde_json::Value>,
) -> Result<(), ProjectFailure> {
    sqlx::query("INSERT INTO linex.audit_events(id,actor_type,actor_user_id,effective_scope,organization_id,project_id,action,target_type,target_id,before_state,after_state,reason,correlation_id,occurred_at) VALUES ($1,'authenticated_user',$2,$3,$4,$5,$6,'project',$5,$7::jsonb,$8::jsonb,$9,$10,clock_timestamp())")
        .bind(AuditEventId::generate().as_uuid()).bind(a.actor().as_uuid()).bind(if a.admin() {"platform_organization"} else {"organization"}).bind(a.org()?.as_uuid()).bind(id.as_uuid()).bind(action).bind(before.map(|v|v.to_string())).bind(after.map(|v|v.to_string())).bind(a.reason().map(AdministrativeReason::as_str)).bind(a.correlation().as_uuid()).execute(&mut **tx).await.map_err(db)?;
    Ok(())
}
async fn mapping(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    id: ProjectId,
) -> Result<Option<ProjectMappings>, ProjectFailure> {
    sqlx::query("SELECT plane_connection_id,plane_discovery_id,plane_workspace,plane_project_id,github_connection_id,github_repository_id FROM linex.project_provider_mappings WHERE organization_id=$1 AND project_id=$2")
        .bind(org.as_uuid()).bind(id.as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?.map(|row|Ok(ProjectMappings {
            plane_connection_id:ProviderConnectionId::from_uuid(row.try_get("plane_connection_id").map_err(internal)?).map_err(internal)?,
            plane_discovery_id:ConnectionOperationId::from_uuid(row.try_get("plane_discovery_id").map_err(internal)?).map_err(internal)?,
            plane_workspace:row.try_get("plane_workspace").map_err(internal)?,plane_project_id:row.try_get("plane_project_id").map_err(internal)?,
            github_connection_id:ProviderConnectionId::from_uuid(row.try_get("github_connection_id").map_err(internal)?).map_err(internal)?,github_repository_id:row.try_get("github_repository_id").map_err(internal)?,
        })).transpose()
}
async fn selection_availability(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    m: &ProjectMappings,
) -> Result<(bool, bool), ProjectFailure> {
    let (plane, git, _) = selections::load(tx, org, m).await?;
    Ok((plane, git))
}
async fn configuration(
    tx: &mut Tx<'_>,
    project: ProjectSummary,
    ingestion_available: bool,
) -> Result<ProjectConfiguration, ProjectFailure> {
    let mappings = mapping(tx, project.organization_id, project.id).await?;
    let (plane, git) = if let Some(m) = &mappings {
        let (plane, _, ready) = selections::load(tx, project.organization_id, m).await?;
        (plane, ready)
    } else {
        (false, false)
    };
    let mut blockers = project_readiness(mappings.is_some(), plane, git);
    let settings_head = settings::head(tx, project.organization_id, project.id)
        .await
        .map_err(|failure| match failure {
            linex_application::project_settings::SettingsFailure::Project(failure) => failure,
            _ => internal(()),
        })?;
    if settings_head.as_ref().is_some_and(|head| {
        linex_application::project_settings::settings_validation_complete(head, mappings.as_ref())
    }) {
        blockers.retain(|blocker| *blocker != ProjectReadinessBlocker::SettingsValidationPending);
    }
    if let Some(head) = &settings_head
        && crate::secrets::settings_ready(tx, project.organization_id, project.id, head.id).await?
    {
        blockers.retain(|blocker| *blocker != ProjectReadinessBlocker::SecretValidationPending);
    }
    setup::enrich_readiness(tx, &project, &mut blockers, ingestion_available).await?;
    if crate::codex_credentials::project_credential_healthy(tx, project.organization_id).await? {
        blockers.retain(|blocker| *blocker != ProjectReadinessBlocker::CodexCredentialPending);
    }
    Ok(ProjectConfiguration {
        project,
        blockers,
        mappings,
    })
}

/// Called only while the authoritative project aggregate is locked. Task
/// creation takes that same lock, so remapping cannot race a new task.
async fn work_interlock_under_project_lock(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    project: ProjectId,
) -> Result<ProjectWorkInterlock, ProjectFailure> {
    let count=sqlx::query_scalar::<_,i64>("SELECT count(*) FROM linex.tasks WHERE organization_id=$1 AND project_id=$2 AND lifecycle_state NOT IN ('completed','canceled','failed')").bind(org.as_uuid()).bind(project.as_uuid()).fetch_one(&mut **tx).await.map_err(db)?;
    Ok(ProjectWorkInterlock::NonterminalTasks(
        u64::try_from(count).map_err(internal)?,
    ))
}
fn mapping_audit(value: Option<&ProjectMappings>) -> serde_json::Value {
    value.map_or(serde_json::Value::Null,|mapping|json!({"plane_connection_id":mapping.plane_connection_id,"plane_discovery_id":mapping.plane_discovery_id,"plane_workspace":mapping.plane_workspace,"plane_project_id":mapping.plane_project_id,"github_connection_id":mapping.github_connection_id,"github_repository_id":mapping.github_repository_id.to_string()}))
}

#[derive(Serialize, Deserialize)]
struct StoredProject {
    id: ProjectId,
    organization_id: OrganizationId,
    name: String,
    lifecycle: String,
    revision: i64,
    created_at: UtcTimestamp,
    updated_at: UtcTimestamp,
}
impl From<&ProjectSummary> for StoredProject {
    fn from(p: &ProjectSummary) -> Self {
        Self {
            id: p.id,
            organization_id: p.organization_id,
            name: p.name.as_str().into(),
            lifecycle: p.lifecycle.as_str().into(),
            revision: p.revision.get(),
            created_at: p.created_at,
            updated_at: p.updated_at,
        }
    }
}
impl TryFrom<StoredProject> for ProjectSummary {
    type Error = ProjectFailure;
    fn try_from(p: StoredProject) -> Result<Self, Self::Error> {
        Ok(Self {
            id: p.id,
            organization_id: p.organization_id,
            name: ProjectName::new(&p.name)?,
            lifecycle: lifecycle(&p.lifecycle)?,
            revision: Revision::new(p.revision).map_err(internal)?,
            created_at: p.created_at,
            updated_at: p.updated_at,
        })
    }
}

impl PostgresPersistence {
    async fn project_list(
        &self,
        a: Access,
        after: Option<ProjectPagePosition>,
        limit: u16,
    ) -> Result<Page<ProjectSummary>, ProjectFailure> {
        if !(1..=100).contains(&limit) {
            return Err(TenancyFailure::InvalidInput.into());
        }
        let mut tx = begin(self, &a, None, false).await?;
        let rows = sqlx::query(PROJECT_PAGE_QUERY)
            .bind(a.org()?.as_uuid())
            .bind(after.map(|v| v.0.as_uuid()))
            .bind(i32::from(limit) + 1)
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?;
        let has_more = rows.len() > usize::from(limit);
        let items = rows
            .iter()
            .take(usize::from(limit))
            .map(summary)
            .collect::<Result<Vec<_>, _>>()?;
        tx.commit().await.map_err(db)?;
        Ok(Page { items, has_more })
    }
    async fn project_create(
        &self,
        a: Access,
        command: CreateProjectCommand,
    ) -> Result<ProjectCreation, ProjectFailure> {
        let mut tx = begin(self, &a, None, false).await?;
        let org = a.org()?;
        sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended($1,0))")
            .bind(format!(
                "project-create:{org}:{}:{}:{:?}",
                a.actor(),
                a.admin(),
                command.idempotency.key_hash
            ))
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        sqlx::query("DELETE FROM linex.project_creation_idempotency WHERE organization_id=$1 AND actor_user_id=$2 AND administrative=$3 AND key_hash=$4 AND expires_at<=clock_timestamp()")
            .bind(org.as_uuid()).bind(a.actor().as_uuid()).bind(a.admin()).bind(command.idempotency.key_hash.as_slice()).execute(&mut *tx).await.map_err(db)?;
        let replay=sqlx::query("SELECT request_fingerprint,response_body::text AS body,project_id FROM linex.project_creation_idempotency WHERE organization_id=$1 AND actor_user_id=$2 AND administrative=$3 AND key_hash=$4")
            .bind(org.as_uuid()).bind(a.actor().as_uuid()).bind(a.admin()).bind(command.idempotency.key_hash.as_slice()).fetch_optional(&mut *tx).await.map_err(db)?;
        if let Some(row) = replay {
            if row
                .try_get::<Vec<u8>, _>("request_fingerprint")
                .map_err(internal)?
                .as_slice()
                != command.idempotency.request_fingerprint
            {
                return Err(TenancyFailure::IdempotencyKeyReused.into());
            }
            let project_id = ProjectId::from_uuid(row.try_get("project_id").map_err(internal)?)
                .map_err(internal)?;
            // An exact replay never discloses an ordinarily unreadable project.
            let current = load(&mut tx, org, project_id).await?;
            if !summary(&current)?.lifecycle.permits_ordinary_read() {
                return Err(TenancyFailure::NotFound.into());
            }
            let stored: StoredProject =
                serde_json::from_str(&row.try_get::<String, _>("body").map_err(internal)?)
                    .map_err(internal)?;
            let project = stored.try_into()?;
            tx.commit().await.map_err(db)?;
            return Ok(ProjectCreation {
                project,
                replayed: true,
            });
        }
        let id = ProjectId::generate();
        sqlx::query("INSERT INTO linex.projects(id,organization_id,created_by_user_id,created_at,display_name,lifecycle_state,revision,updated_at,grant_generation) VALUES ($1,$2,$3,clock_timestamp(),$4,'draft',1,clock_timestamp(),1)")
            .bind(id.as_uuid()).bind(org.as_uuid()).bind(a.actor().as_uuid()).bind(command.name.as_str()).execute(&mut *tx).await.map_err(db)?;
        let project = summary(&load(&mut tx, org, id).await?)?;
        audit(
            &mut tx,
            &a,
            id,
            "project.create",
            None,
            Some(json!({"name":project.name.as_str(),"lifecycle":"draft","revision":1})),
        )
        .await?;
        increment_generation(&mut tx, org).await?;
        sqlx::query("INSERT INTO linex.project_creation_idempotency(organization_id,actor_user_id,administrative,key_hash,request_fingerprint,project_id,response_body,expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7::jsonb,clock_timestamp()+interval '24 hours')")
            .bind(org.as_uuid()).bind(a.actor().as_uuid()).bind(a.admin()).bind(command.idempotency.key_hash.as_slice()).bind(command.idempotency.request_fingerprint.as_slice()).bind(id.as_uuid()).bind(serde_json::to_string(&StoredProject::from(&project)).map_err(internal)?).execute(&mut *tx).await.map_err(db)?;
        tx.commit().await.map_err(db)?;
        Ok(ProjectCreation {
            project,
            replayed: false,
        })
    }
    async fn project_configuration(
        &self,
        a: Access,
        id: ProjectId,
    ) -> Result<ProjectConfiguration, ProjectFailure> {
        let mut tx = begin(self, &a, Some(id), false).await?;
        let project = summary(&load(&mut tx, a.org()?, id).await?)?;
        if !project.lifecycle.permits_ordinary_read() {
            return Err(TenancyFailure::NotFound.into());
        }
        let value = configuration(&mut tx, project, self.plane_ingestion_available).await?;
        if a.admin() {
            audit(&mut tx, &a, id, "project.read_as_admin", None, None).await?;
        }
        tx.commit().await.map_err(db)?;
        Ok(value)
    }
    async fn project_edit(
        &self,
        a: Access,
        id: ProjectId,
        command: EditProjectCommand,
    ) -> Result<ProjectConfiguration, ProjectFailure> {
        if let Some(m) = &command.mappings {
            m.validate()?;
        }
        let mut tx = begin(self, &a, Some(id), false).await?;
        let old = summary(&load(&mut tx, a.org()?, id).await?)?;
        if old.revision != command.expected {
            return Err(ProjectPolicyError::RevisionConflict.into());
        }
        let previous = mapping(&mut tx, a.org()?, id).await?;
        let resources_changed = match (&previous, &command.mappings) {
            (Some(before), Some(after)) => !before.selects_same_resources(after),
            (None, None) => false,
            _ => true,
        };
        guard_project_remap(
            old.lifecycle,
            resources_changed,
            work_interlock_under_project_lock(&mut tx, a.org()?, id)
                .await?
                .nonterminal_count(),
        )?;
        if let Some(m) = &command.mappings {
            if previous.as_ref() != Some(m) {
                let (plane, git) = selection_availability(&mut tx, a.org()?, m).await?;
                if !plane || !git {
                    return Err(TenancyFailure::NotFound.into());
                }
                sqlx::query("INSERT INTO linex.project_provider_mappings(project_id,organization_id,lifecycle_state,plane_connection_id,plane_discovery_id,plane_workspace,plane_project_id,github_connection_id,github_repository_id) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT(project_id) DO UPDATE SET plane_connection_id=EXCLUDED.plane_connection_id,plane_discovery_id=EXCLUDED.plane_discovery_id,plane_workspace=EXCLUDED.plane_workspace,plane_project_id=EXCLUDED.plane_project_id,github_connection_id=EXCLUDED.github_connection_id,github_repository_id=EXCLUDED.github_repository_id")
                .bind(id.as_uuid()).bind(a.org()?.as_uuid()).bind(old.lifecycle.as_str()).bind(m.plane_connection_id.as_uuid()).bind(m.plane_discovery_id.as_uuid()).bind(&m.plane_workspace).bind(&m.plane_project_id).bind(m.github_connection_id.as_uuid()).bind(m.github_repository_id).execute(&mut *tx).await.map_err(db)?;
            }
        } else if previous.is_some() {
            sqlx::query("DELETE FROM linex.project_provider_mappings WHERE organization_id=$1 AND project_id=$2").bind(a.org()?.as_uuid()).bind(id.as_uuid()).execute(&mut *tx).await.map_err(db)?;
        }
        if previous != command.mappings {
            settings::capture_mapping_edit(&mut tx, self, &a, &old, command.mappings.clone())
                .await?;
        }
        let changed = sqlx::query("UPDATE linex.projects SET display_name=$3,revision=revision+1,updated_at=clock_timestamp() WHERE organization_id=$1 AND id=$2 AND revision=$4 AND revision<9223372036854775807")
            .bind(a.org()?.as_uuid()).bind(id.as_uuid()).bind(command.name.as_str()).bind(command.expected.get()).execute(&mut *tx).await.map_err(db)?.rows_affected();
        if changed != 1 {
            return Err(ProjectPolicyError::RevisionConflict.into());
        }
        let project = summary(&load(&mut tx, a.org()?, id).await?)?;
        audit(&mut tx,&a,id,"project.edit",Some(json!({"name":old.name.as_str(),"revision":old.revision.get(),"mappings":mapping_audit(previous.as_ref())})),Some(json!({"name":project.name.as_str(),"revision":project.revision.get(),"mappings":mapping_audit(command.mappings.as_ref())}))).await?;
        let value = configuration(&mut tx, project, self.plane_ingestion_available).await?;
        tx.commit().await.map_err(db)?;
        Ok(value)
    }
    async fn project_transition(
        &self,
        a: Access,
        id: ProjectId,
        command: TransitionProjectCommand,
    ) -> Result<PgRow, ProjectFailure> {
        if matches!(a, Access::Configure(_))
            && matches!(
                command.transition,
                ProjectTransition::Delete | ProjectTransition::Restore
            )
        {
            return Err(TenancyFailure::Forbidden.into());
        }
        let recovery = matches!(
            command.transition,
            ProjectTransition::Delete | ProjectTransition::Restore
        );
        let mut tx = begin(self, &a, Some(id), recovery).await?;
        let organization_state = sqlx::query_scalar::<_, String>(
            "SELECT lifecycle_state FROM linex.organizations WHERE id=$1",
        )
        .bind(a.org()?.as_uuid())
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
        linex_application::projects::require_project_enable_authority(
            organization_state == "active",
            command.transition,
        )?;
        let row = load(&mut tx, a.org()?, id).await?;
        let old = summary(&row)?;
        let blockers = configuration(&mut tx, old.clone(), self.plane_ingestion_available)
            .await?
            .blockers;
        let now = sqlx::query("SELECT clock_timestamp() AS observed_at")
            .fetch_one(&mut *tx)
            .await
            .map_err(db)?;
        let now = ts(&now, "observed_at")?;
        let decision = decide_project_transition(
            old.lifecycle,
            old.revision,
            command.expected,
            command.transition,
            &old.name,
            command.typed_name.as_deref(),
            blockers.is_empty(),
            now,
            optional_ts(&row, "recovery_deadline")?,
        )?;
        let grants: i64 = row.try_get("grant_generation").map_err(internal)?;
        let grants = grants
            .checked_add(i64::from(decision.revoke_grants))
            .ok_or_else(|| internal(()))?;
        let next_revision = old
            .revision
            .get()
            .checked_add(1)
            .ok_or_else(|| internal(()))?;
        sqlx::query("INSERT INTO linex.project_lifecycle_records(id,organization_id,project_id,revision,lifecycle_state,grant_generation,cancellation,revoke_grants,recorded_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)")
            .bind(AuditEventId::generate().as_uuid()).bind(a.org()?.as_uuid()).bind(id.as_uuid()).bind(next_revision).bind(decision.next.as_str()).bind(grants).bind(match decision.cancellation {ProjectCancellation::None=>"none",ProjectCancellation::Queued=>"queued",ProjectCancellation::All=>"all"}).bind(decision.revoke_grants).bind(now.as_offset_datetime()).execute(&mut *tx).await.map_err(db)?;
        crate::workflow::consume_project_barrier(
            &mut tx,
            (a.org()?, id),
            (a.actor(), a.correlation()),
            old.revision,
            linex_application::projects::ProjectLifecycleBarrier {
                revision: Revision::new(next_revision).map_err(internal)?,
                grant_generation: Revision::new(grants).map_err(internal)?,
                cancellation: decision.cancellation,
                recorded_at: now,
            },
            a.reason().map(AdministrativeReason::as_str),
        )
        .await?;
        let changed=sqlx::query("UPDATE linex.projects SET lifecycle_state=$3,revision=$4,updated_at=$5,deleted_at=$6,recovery_deadline=$7,grant_generation=$8 WHERE organization_id=$1 AND id=$2 AND revision=$9")
            .bind(a.org()?.as_uuid()).bind(id.as_uuid()).bind(decision.next.as_str()).bind(next_revision).bind(now.as_offset_datetime()).bind(if decision.next==ProjectLifecycle::Deleting {Some(now.as_offset_datetime())} else {None}).bind(decision.recovery_deadline.map(UtcTimestamp::as_offset_datetime)).bind(grants).bind(old.revision.get()).execute(&mut *tx).await.map_err(db)?.rows_affected();
        if changed != 1 {
            return Err(ProjectPolicyError::RevisionConflict.into());
        }
        sqlx::query("UPDATE linex.project_provider_mappings SET lifecycle_state=$3 WHERE organization_id=$1 AND project_id=$2")
            .bind(a.org()?.as_uuid()).bind(id.as_uuid()).bind(decision.next.as_str()).execute(&mut *tx).await.map_err(db)?;
        if recovery {
            sqlx::query("UPDATE linex.project_role_assignments SET project_available=$3 WHERE organization_id=$1 AND project_id=$2")
                .bind(a.org()?.as_uuid()).bind(id.as_uuid()).bind(decision.next.permits_ordinary_read()).execute(&mut *tx).await.map_err(db)?;
        }
        increment_generation(&mut tx, a.org()?).await?;
        audit(&mut tx,&a,id,match command.transition {ProjectTransition::Enable=>"project.enable",ProjectTransition::Disable=>"project.disable",ProjectTransition::Delete=>"project.delete",ProjectTransition::Restore=>"project.restore"},Some(json!({"lifecycle":old.lifecycle.as_str(),"revision":old.revision.get()})),Some(json!({"lifecycle":decision.next.as_str(),"revision":next_revision,"grant_generation":grants}))).await?;
        let result = load(&mut tx, a.org()?, id).await?;
        tx.commit().await.map_err(db)?;
        Ok(result)
    }
    async fn project_recovery(
        &self,
        a: Access,
        id: ProjectId,
    ) -> Result<RecoverableProject, ProjectFailure> {
        let mut tx = begin(self, &a, Some(id), true).await?;
        let value = recoverable(&load(&mut tx, a.org()?, id).await?)?;
        audit(&mut tx, &a, id, "project.recovery", None, None).await?;
        tx.commit().await.map_err(db)?;
        Ok(value)
    }
}

impl ProjectRepository for PostgresPersistence {
    fn choices(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        kind: ProjectChoiceKind,
        after: Option<ProjectChoicePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectProviderChoice>, ProjectFailure>> {
        Box::pin(async move {
            self.project_choices(
                Access::Configure(grant),
                grant
                    .scope()
                    .project_id()
                    .ok_or(TenancyFailure::Forbidden)?,
                kind,
                after,
                limit,
            )
            .await
        })
    }
    fn list(
        &self,
        m: OrganizationMemberContext,
        after: Option<ProjectPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectSummary>, ProjectFailure>> {
        Box::pin(self.project_list(Access::Member(m), after, limit))
    }
    fn create(
        &self,
        o: OrganizationOwnerContext,
        c: CreateProjectCommand,
    ) -> BoxFuture<'_, Result<ProjectCreation, ProjectFailure>> {
        Box::pin(self.project_create(Access::Owner(o), c))
    }
    fn configuration(
        &self,
        g: AuthorizationGrant<ConfigureProjectSettings>,
    ) -> BoxFuture<'_, Result<ProjectConfiguration, ProjectFailure>> {
        Box::pin(self.project_configuration(
            Access::Configure(g),
            g.scope().project_id().expect("project capability"),
        ))
    }
    fn edit(
        &self,
        g: AuthorizationGrant<ConfigureProjectSettings>,
        c: EditProjectCommand,
    ) -> BoxFuture<'_, Result<ProjectConfiguration, ProjectFailure>> {
        Box::pin(self.project_edit(
            Access::Configure(g),
            g.scope().project_id().expect("project capability"),
            c,
        ))
    }
    fn transition(
        &self,
        g: AuthorizationGrant<ConfigureProjectSettings>,
        c: TransitionProjectCommand,
    ) -> BoxFuture<'_, Result<ProjectSummary, ProjectFailure>> {
        Box::pin(async move {
            summary(
                &self
                    .project_transition(
                        Access::Configure(g),
                        g.scope().project_id().ok_or(TenancyFailure::Forbidden)?,
                        c,
                    )
                    .await?,
            )
        })
    }
    fn delete(
        &self,
        o: OrganizationOwnerContext,
        id: ProjectId,
        c: TransitionProjectCommand,
    ) -> BoxFuture<'_, Result<RecoverableProject, ProjectFailure>> {
        Box::pin(async move {
            if c.transition != ProjectTransition::Delete {
                return Err(TenancyFailure::InvalidInput.into());
            }
            recoverable(&self.project_transition(Access::Owner(o), id, c).await?)
        })
    }
    fn recovery(
        &self,
        o: OrganizationOwnerContext,
        id: ProjectId,
    ) -> BoxFuture<'_, Result<RecoverableProject, ProjectFailure>> {
        Box::pin(self.project_recovery(Access::Owner(o), id))
    }
    fn restore(
        &self,
        o: OrganizationOwnerContext,
        id: ProjectId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<ProjectSummary, ProjectFailure>> {
        Box::pin(async move {
            summary(
                &self
                    .project_transition(
                        Access::Owner(o),
                        id,
                        TransitionProjectCommand {
                            expected,
                            transition: ProjectTransition::Restore,
                            typed_name: None,
                        },
                    )
                    .await?,
            )
        })
    }
}
impl PlatformProjectRepository for PostgresPersistence {
    fn choices_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        kind: ProjectChoiceKind,
        after: Option<ProjectChoicePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectProviderChoice>, ProjectFailure>> {
        Box::pin(self.project_choices(Access::Admin(admin, reason), project, kind, after, limit))
    }
    fn list_as_admin(
        &self,
        a: PlatformAdminContext,
        r: AdministrativeReason,
        after: Option<ProjectPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectSummary>, ProjectFailure>> {
        Box::pin(self.project_list(Access::Admin(a, r), after, limit))
    }
    fn create_as_admin(
        &self,
        a: PlatformAdminContext,
        r: AdministrativeReason,
        c: CreateProjectCommand,
    ) -> BoxFuture<'_, Result<ProjectCreation, ProjectFailure>> {
        Box::pin(self.project_create(Access::Admin(a, r), c))
    }
    fn configuration_as_admin(
        &self,
        a: PlatformAdminContext,
        r: AdministrativeReason,
        id: ProjectId,
    ) -> BoxFuture<'_, Result<ProjectConfiguration, ProjectFailure>> {
        Box::pin(self.project_configuration(Access::Admin(a, r), id))
    }
    fn edit_as_admin(
        &self,
        a: PlatformAdminContext,
        r: AdministrativeReason,
        id: ProjectId,
        c: EditProjectCommand,
    ) -> BoxFuture<'_, Result<ProjectConfiguration, ProjectFailure>> {
        Box::pin(self.project_edit(Access::Admin(a, r), id, c))
    }
    fn transition_as_admin(
        &self,
        a: PlatformAdminContext,
        r: AdministrativeReason,
        id: ProjectId,
        c: TransitionProjectCommand,
    ) -> BoxFuture<'_, Result<ProjectSummary, ProjectFailure>> {
        Box::pin(async move {
            if matches!(
                c.transition,
                ProjectTransition::Delete | ProjectTransition::Restore
            ) {
                return Err(TenancyFailure::InvalidInput.into());
            }
            summary(&self.project_transition(Access::Admin(a, r), id, c).await?)
        })
    }
    fn delete_as_admin(
        &self,
        a: PlatformAdminContext,
        r: AdministrativeReason,
        id: ProjectId,
        c: TransitionProjectCommand,
    ) -> BoxFuture<'_, Result<RecoverableProject, ProjectFailure>> {
        Box::pin(async move {
            if c.transition != ProjectTransition::Delete {
                return Err(TenancyFailure::InvalidInput.into());
            }
            recoverable(&self.project_transition(Access::Admin(a, r), id, c).await?)
        })
    }
    fn recovery_as_admin(
        &self,
        a: PlatformAdminContext,
        r: AdministrativeReason,
        id: ProjectId,
    ) -> BoxFuture<'_, Result<RecoverableProject, ProjectFailure>> {
        Box::pin(self.project_recovery(Access::Admin(a, r), id))
    }
    fn restore_as_admin(
        &self,
        a: PlatformAdminContext,
        r: AdministrativeReason,
        id: ProjectId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<ProjectSummary, ProjectFailure>> {
        Box::pin(async move {
            summary(
                &self
                    .project_transition(
                        Access::Admin(a, r),
                        id,
                        TransitionProjectCommand {
                            expected,
                            transition: ProjectTransition::Restore,
                            typed_name: None,
                        },
                    )
                    .await?,
            )
        })
    }
}
