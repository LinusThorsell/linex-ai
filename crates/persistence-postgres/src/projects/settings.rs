//! Append-only settings under the existing fresh-authority/project locks.
use super::{
    Access, AdministrativeReason, AuthorizationGrant, BoxFuture, ConfigureProjectSettings,
    ConnectionOperationId, OrganizationId, Page, PgRow, PlatformAdminContext, PostgresPersistence,
    ProjectFailure, ProjectId, ProjectLifecycle, ProjectMappings, ProjectPolicyError,
    ProjectSummary, ProviderConnectionId, Revision, Row, TenancyFailure, Tx, UserId, audit, begin,
    configuration, db, internal, load, mapping, mapping_audit, summary, ts,
};
use linex_application::project_settings::{
    CurrentProjectSettings, PlatformProjectSettingsRepository, ProjectSettingsRepository,
    ReplaceProjectSettings, SettingsFailure, SettingsRevision, guard_settings_change,
    validate_settings,
};
use linex_domain::{SettingsDefaults, SettingsRevisionId};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub(crate) const SETTINGS_HISTORY_QUERY: &str = "SELECT id,organization_id,project_id,number,project_revision,grant_generation,author_user_id,created_at,requested::text,defaults::text,effective::text,mappings::text FROM linex.project_settings_revisions WHERE organization_id=$1 AND project_id=$2 AND ($3::bigint IS NULL OR number<$3) ORDER BY number DESC LIMIT $4";

fn failure<T>(_: T) -> SettingsFailure {
    TenancyFailure::Internal.into()
}
fn database(error: sqlx::Error) -> SettingsFailure {
    db(error).into()
}
fn decode<T: serde::de::DeserializeOwned>(row: &PgRow, key: &str) -> Result<T, SettingsFailure> {
    serde_json::from_str(&row.try_get::<String, _>(key).map_err(failure)?).map_err(failure)
}
#[derive(Serialize, Deserialize)]
struct MappingSnapshot {
    plane_connection_id: ProviderConnectionId,
    plane_discovery_id: ConnectionOperationId,
    plane_workspace: String,
    plane_project_id: String,
    github_connection_id: ProviderConnectionId,
    github_repository_id: String,
}
fn decode_revision(row: &PgRow) -> Result<SettingsRevision, SettingsFailure> {
    let mappings = row
        .try_get::<Option<String>, _>("mappings")
        .map_err(failure)?
        .map(|value| -> Result<ProjectMappings, SettingsFailure> {
            let m: MappingSnapshot = serde_json::from_str(&value).map_err(failure)?;
            Ok(ProjectMappings {
                plane_connection_id: m.plane_connection_id,
                plane_discovery_id: m.plane_discovery_id,
                plane_workspace: m.plane_workspace,
                plane_project_id: m.plane_project_id,
                github_connection_id: m.github_connection_id,
                github_repository_id: m.github_repository_id.parse().map_err(failure)?,
            })
        })
        .transpose()?;
    Ok(SettingsRevision {
        id: SettingsRevisionId::from_uuid(row.try_get("id").map_err(failure)?).map_err(failure)?,
        organization_id: OrganizationId::from_uuid(
            row.try_get("organization_id").map_err(failure)?,
        )
        .map_err(failure)?,
        project_id: ProjectId::from_uuid(row.try_get("project_id").map_err(failure)?)
            .map_err(failure)?,
        number: Revision::new(row.try_get("number").map_err(failure)?).map_err(failure)?,
        project_revision: Revision::new(row.try_get("project_revision").map_err(failure)?)
            .map_err(failure)?,
        grant_generation: Revision::new(row.try_get("grant_generation").map_err(failure)?)
            .map_err(failure)?,
        author: UserId::from_uuid(row.try_get("author_user_id").map_err(failure)?)
            .map_err(failure)?,
        created_at: ts(row, "created_at")?,
        requested: decode(row, "requested")?,
        defaults: decode(row, "defaults")?,
        effective: decode(row, "effective")?,
        mappings,
    })
}
pub(super) async fn head(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    project: ProjectId,
) -> Result<Option<SettingsRevision>, SettingsFailure> {
    sqlx::query("SELECT r.id,r.organization_id,r.project_id,r.number,r.project_revision,r.grant_generation,r.author_user_id,r.created_at,r.requested::text,r.defaults::text,r.effective::text,r.mappings::text FROM linex.project_settings_heads h JOIN linex.project_settings_revisions r USING(organization_id,project_id,number) WHERE h.organization_id=$1 AND h.project_id=$2")
        .bind(org.as_uuid()).bind(project.as_uuid()).fetch_optional(&mut **tx).await.map_err(database)?.as_ref().map(decode_revision).transpose()
}
async fn defaults(
    tx: &mut Tx<'_>,
    p: &PostgresPersistence,
    org: OrganizationId,
    mappings: Option<&ProjectMappings>,
) -> Result<SettingsDefaults, SettingsFailure> {
    let mut defaults = p.settings_defaults.clone();
    if let Some(m) = mappings {
        defaults.target_branch=sqlx::query_scalar::<_,Option<String>>("SELECT default_branch FROM linex.github_repositories WHERE organization_id=$1 AND connection_id=$2 AND external_id=$3")
            .bind(org.as_uuid()).bind(m.github_connection_id.as_uuid()).bind(m.github_repository_id).fetch_optional(&mut **tx).await.map_err(database)?.flatten();
    }
    Ok(defaults)
}

struct ResolvedRevision {
    requested: linex_domain::ProjectSettings,
    effective: linex_domain::EffectiveProjectSettings,
    defaults: SettingsDefaults,
    mappings: Option<ProjectMappings>,
}
async fn append(
    tx: &mut Tx<'_>,
    a: &Access,
    project: &ProjectSummary,
    grant_generation: i64,
    previous: Option<&SettingsRevision>,
    parts: ResolvedRevision,
) -> Result<SettingsRevision, SettingsFailure> {
    let ResolvedRevision {
        requested,
        effective,
        defaults,
        mappings,
    } = parts;
    let id = project.id;
    let number = previous
        .map_or(Some(1), |r| r.number.get().checked_add(1))
        .ok_or_else(|| failure(()))?;
    let project_revision = project
        .revision
        .get()
        .checked_add(1)
        .ok_or_else(|| failure(()))?;
    let revision_id = SettingsRevisionId::generate();
    sqlx::query("INSERT INTO linex.project_settings_revisions(id,organization_id,project_id,number,project_revision,grant_generation,author_user_id,created_at,requested,defaults,effective,mappings) VALUES ($1,$2,$3,$4,$5,$6,$7,clock_timestamp(),$8::jsonb,$9::jsonb,$10::jsonb,$11::jsonb)")
            .bind(revision_id.as_uuid()).bind(a.org()?.as_uuid()).bind(id.as_uuid()).bind(number).bind(project_revision).bind(grant_generation).bind(a.actor().as_uuid())
            .bind(serde_json::to_string(&requested).map_err(failure)?).bind(serde_json::to_string(&defaults).map_err(failure)?).bind(serde_json::to_string(&effective).map_err(failure)?)
            .bind(mappings.as_ref().map(|m|mapping_audit(Some(m)).to_string())).execute(&mut **tx).await.map_err(database)?;
    crate::secrets::save_settings_references(
        tx,
        a.org()?,
        id,
        revision_id,
        grant_generation,
        number,
        &requested.secrets,
    )
    .await
    .map_err(|error| match error {
        TenancyFailure::InvalidInput => {
            linex_domain::project_settings::SettingsValidationError { field: "secrets" }.into()
        }
        other => SettingsFailure::from(ProjectFailure::from(other)),
    })?;
    sqlx::query("INSERT INTO linex.project_settings_heads(project_id,organization_id,number) VALUES ($1,$2,$3) ON CONFLICT(project_id) DO UPDATE SET number=EXCLUDED.number WHERE project_settings_heads.organization_id=EXCLUDED.organization_id")
            .bind(id.as_uuid()).bind(a.org()?.as_uuid()).bind(number).execute(&mut **tx).await.map_err(database)?;
    audit(tx,a,id,"project.settings.replace",Some(json!({"number":previous.as_ref().map(|r|r.number.get()),"project_revision":project.revision.get()})),Some(json!({"number":number,"revision_id":revision_id,"project_revision":project_revision,"secret_reference_count":requested.secrets.len()}))).await?;
    let revision = head(tx, a.org()?, id).await?.ok_or_else(|| failure(()))?;
    Ok(revision)
}
/// Mapping writes participate in the same immutable history and transaction.
/// No competing provider-selection source is introduced.
pub(super) async fn capture_mapping_edit(
    tx: &mut Tx<'_>,
    p: &PostgresPersistence,
    a: &Access,
    project: &ProjectSummary,
    mappings: Option<ProjectMappings>,
) -> Result<(), ProjectFailure> {
    let previous = head(tx, a.org()?, project.id)
        .await
        .map_err(project_error)?;
    if let Some(previous) = previous {
        let defaults = defaults(tx, p, a.org()?, mappings.as_ref())
            .await
            .map_err(project_error)?;
        let syntax = p
            .script_syntax
            .as_ref()
            .ok_or(TenancyFailure::Unavailable)?;
        let (requested, effective) =
            validate_settings(previous.requested.clone(), &defaults, syntax.as_ref())
                .await
                .map_err(project_error)?;
        let row = load(tx, a.org()?, project.id).await?;
        append(
            tx,
            a,
            project,
            row.try_get("grant_generation").map_err(internal)?,
            Some(&previous),
            ResolvedRevision {
                requested,
                effective,
                defaults,
                mappings,
            },
        )
        .await
        .map_err(project_error)?;
    }
    Ok(())
}
fn project_error(failure: SettingsFailure) -> ProjectFailure {
    match failure {
        SettingsFailure::Project(p) => p,
        SettingsFailure::Invalid(_) | SettingsFailure::Syntax { .. } => {
            TenancyFailure::InvalidInput.into()
        }
        SettingsFailure::ValidatorUnavailable => TenancyFailure::Unavailable.into(),
    }
}

impl PostgresPersistence {
    async fn settings_current(
        &self,
        a: Access,
        id: ProjectId,
    ) -> Result<CurrentProjectSettings, SettingsFailure> {
        let mut tx = begin(self, &a, Some(id), false).await?;
        let project = summary(&load(&mut tx, a.org()?, id).await?)?;
        if !project.lifecycle.permits_ordinary_read() {
            return Err(TenancyFailure::NotFound.into());
        }
        let head = head(&mut tx, a.org()?, id).await?;
        let mappings = mapping(&mut tx, a.org()?, id).await?;
        let defaults = defaults(&mut tx, self, a.org()?, mappings.as_ref()).await?;
        if a.admin() {
            audit(
                &mut tx,
                &a,
                id,
                "project.settings.read_as_admin",
                None,
                None,
            )
            .await?;
        }
        tx.commit().await.map_err(database)?;
        Ok(CurrentProjectSettings {
            project_revision: project.revision,
            head,
            defaults,
        })
    }
    async fn settings_history(
        &self,
        a: Access,
        id: ProjectId,
        before: Option<Revision>,
        limit: u16,
    ) -> Result<Page<SettingsRevision>, SettingsFailure> {
        if !(1..=25).contains(&limit) {
            return Err(TenancyFailure::InvalidInput.into());
        }
        let mut tx = begin(self, &a, Some(id), false).await?;
        let project = summary(&load(&mut tx, a.org()?, id).await?)?;
        if !project.lifecycle.permits_ordinary_read() {
            return Err(TenancyFailure::NotFound.into());
        }
        if let Some(anchor) = before {
            let exists = sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM linex.project_settings_revisions WHERE organization_id=$1 AND project_id=$2 AND number=$3)")
                .bind(a.org()?.as_uuid()).bind(id.as_uuid()).bind(anchor.get()).fetch_one(&mut *tx).await.map_err(database)?;
            if !exists {
                return Err(TenancyFailure::InvalidInput.into());
            }
        }
        let rows = sqlx::query(SETTINGS_HISTORY_QUERY)
            .bind(a.org()?.as_uuid())
            .bind(id.as_uuid())
            .bind(before.map(Revision::get))
            .bind(i32::from(limit) + 1)
            .fetch_all(&mut *tx)
            .await
            .map_err(database)?;
        let has_more = rows.len() > usize::from(limit);
        let items = rows
            .iter()
            .take(usize::from(limit))
            .map(decode_revision)
            .collect::<Result<Vec<_>, _>>()?;
        if a.admin() {
            audit(
                &mut tx,
                &a,
                id,
                "project.settings.history_as_admin",
                None,
                None,
            )
            .await?;
        }
        tx.commit().await.map_err(database)?;
        Ok(Page { items, has_more })
    }
    async fn settings_replace(
        &self,
        a: Access,
        id: ProjectId,
        command: ReplaceProjectSettings,
    ) -> Result<SettingsRevision, SettingsFailure> {
        let mut tx = begin(self, &a, Some(id), false).await?;
        let row = load(&mut tx, a.org()?, id).await?;
        let project = summary(&row)?;
        if !project.lifecycle.permits_ordinary_read() {
            return Err(TenancyFailure::NotFound.into());
        }
        let previous = head(&mut tx, a.org()?, id).await?;
        if project.revision != command.expected_project_revision
            || previous.as_ref().map(|r| r.number) != command.expected_settings_number
        {
            return Err(ProjectFailure::Policy(ProjectPolicyError::RevisionConflict).into());
        }
        let mappings = mapping(&mut tx, a.org()?, id).await?;
        let defaults = defaults(&mut tx, self, a.org()?, mappings.as_ref()).await?;
        let syntax = self
            .script_syntax
            .as_ref()
            .ok_or(SettingsFailure::ValidatorUnavailable)?;
        let (requested, effective) =
            validate_settings(command.requested, &defaults, syntax.as_ref()).await?;
        let project_revision = project
            .revision
            .get()
            .checked_add(1)
            .ok_or_else(|| failure(()))?;
        let revision = append(
            &mut tx,
            &a,
            &project,
            row.try_get("grant_generation").map_err(failure)?,
            previous.as_ref(),
            ResolvedRevision {
                requested,
                effective,
                defaults,
                mappings,
            },
        )
        .await?;
        let candidate_blockers = if project.lifecycle == ProjectLifecycle::Enabled {
            configuration(&mut tx, project.clone(), self.plane_ingestion_available)
                .await?
                .blockers
        } else {
            Vec::new()
        };
        guard_settings_change(project.lifecycle, &candidate_blockers)?;
        let affected=sqlx::query("UPDATE linex.projects SET revision=$3,updated_at=clock_timestamp() WHERE organization_id=$1 AND id=$2 AND revision=$4")
            .bind(a.org()?.as_uuid()).bind(id.as_uuid()).bind(project_revision).bind(project.revision.get()).execute(&mut *tx).await.map_err(database)?.rows_affected();
        if affected != 1 {
            return Err(ProjectFailure::Policy(ProjectPolicyError::RevisionConflict).into());
        }
        tx.commit().await.map_err(database)?;
        Ok(revision)
    }
}
impl ProjectSettingsRepository for PostgresPersistence {
    fn current(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
    ) -> BoxFuture<'_, Result<CurrentProjectSettings, SettingsFailure>> {
        Box::pin(async move {
            let id = grant
                .scope()
                .project_id()
                .ok_or(TenancyFailure::Forbidden)?;
            self.settings_current(Access::Configure(grant), id).await
        })
    }
    fn history(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        before: Option<Revision>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<SettingsRevision>, SettingsFailure>> {
        Box::pin(async move {
            let id = grant
                .scope()
                .project_id()
                .ok_or(TenancyFailure::Forbidden)?;
            self.settings_history(Access::Configure(grant), id, before, limit)
                .await
        })
    }
    fn replace(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        command: ReplaceProjectSettings,
    ) -> BoxFuture<'_, Result<SettingsRevision, SettingsFailure>> {
        Box::pin(async move {
            let id = grant
                .scope()
                .project_id()
                .ok_or(TenancyFailure::Forbidden)?;
            self.settings_replace(Access::Configure(grant), id, command)
                .await
        })
    }
}
impl PlatformProjectSettingsRepository for PostgresPersistence {
    fn current_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
    ) -> BoxFuture<'_, Result<CurrentProjectSettings, SettingsFailure>> {
        Box::pin(self.settings_current(Access::Admin(admin, reason), project))
    }
    fn history_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        before: Option<Revision>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<SettingsRevision>, SettingsFailure>> {
        Box::pin(self.settings_history(Access::Admin(admin, reason), project, before, limit))
    }
    fn replace_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        command: ReplaceProjectSettings,
    ) -> BoxFuture<'_, Result<SettingsRevision, SettingsFailure>> {
        Box::pin(self.settings_replace(Access::Admin(admin, reason), project, command))
    }
}
