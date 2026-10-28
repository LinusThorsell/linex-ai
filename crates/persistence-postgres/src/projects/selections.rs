//! Relational observation loading; the application decides availability/readiness.
use super::{ProjectFailure, ProjectMappings, Tx, db, internal};
use linex_application::{
    connections::ConnectionOperationState,
    git_connections::state::GitConnectionState,
    projects::{ProjectGitSelectionFacts, ProjectPlaneSelectionFacts},
};
use linex_domain::{CredentialVersionId, OrganizationId, Revision};
use sqlx::Row;

pub(super) async fn load(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    m: &ProjectMappings,
) -> Result<(bool, bool, bool), ProjectFailure> {
    let plane=sqlx::query("SELECT c.removed_at,c.workspace_slug AS current_workspace,c.revision AS current_revision,c.current_version_id,o.workspace_slug,o.connection_revision,o.credential_version_id,o.state,o.complete,(SELECT recent.id FROM linex.plane_connection_operations recent WHERE recent.organization_id=c.organization_id AND recent.connection_id=c.id AND recent.kind='discover' AND recent.state='succeeded' AND recent.complete AND recent.connection_revision=c.revision AND recent.credential_version_id=c.current_version_id AND recent.workspace_slug=c.workspace_slug ORDER BY recent.sequence DESC LIMIT 1) AS current_discovery_id FROM linex.plane_discovered_projects d JOIN linex.plane_connection_operations o ON o.organization_id=d.organization_id AND o.connection_id=d.connection_id AND o.id=d.operation_id JOIN linex.plane_connections c ON c.organization_id=o.organization_id AND c.id=o.connection_id WHERE d.organization_id=$1 AND d.connection_id=$2 AND d.operation_id=$3 AND d.external_id=$4")
        .bind(org.as_uuid()).bind(m.plane_connection_id.as_uuid()).bind(m.plane_discovery_id.as_uuid()).bind(&m.plane_project_id).fetch_optional(&mut **tx).await.map_err(db)?;
    let plane = plane
        .map(|row| {
            Ok::<_, ProjectFailure>(ProjectPlaneSelectionFacts {
                snapshot_is_current: row
                    .try_get::<Option<uuid::Uuid>, _>("current_discovery_id")
                    .map_err(internal)?
                    == Some(m.plane_discovery_id.as_uuid()),
                removed: row
                    .try_get::<Option<time::OffsetDateTime>, _>("removed_at")
                    .map_err(internal)?
                    .is_some(),
                operation_state: match row.try_get::<&str, _>("state").map_err(internal)? {
                    "pending" => ConnectionOperationState::Pending,
                    "running" => ConnectionOperationState::Running,
                    "succeeded" => ConnectionOperationState::Succeeded,
                    "failed" => ConnectionOperationState::Failed,
                    "canceled" => ConnectionOperationState::Canceled,
                    _ => return Err(internal(())),
                },
                complete: row.try_get("complete").map_err(internal)?,
                workspace: row.try_get("workspace_slug").map_err(internal)?,
                current_workspace: row.try_get("current_workspace").map_err(internal)?,
                operation_revision: Revision::new(
                    row.try_get("connection_revision").map_err(internal)?,
                )
                .map_err(internal)?,
                current_revision: Revision::new(row.try_get("current_revision").map_err(internal)?)
                    .map_err(internal)?,
                credential_version: CredentialVersionId::from_uuid(
                    row.try_get("credential_version_id").map_err(internal)?,
                )
                .map_err(internal)?,
                current_credential_version: CredentialVersionId::from_uuid(
                    row.try_get("current_version_id").map_err(internal)?,
                )
                .map_err(internal)?,
            })
        })
        .transpose()?
        .is_some_and(|facts| facts.selectable(&m.plane_workspace));
    let git=sqlx::query("SELECT c.state,r.health,r.invalidated_at,r.archived,r.disabled FROM linex.github_repositories r JOIN linex.github_connections c ON c.organization_id=r.organization_id AND c.id=r.connection_id WHERE r.organization_id=$1 AND r.connection_id=$2 AND r.external_id=$3")
        .bind(org.as_uuid()).bind(m.github_connection_id.as_uuid()).bind(m.github_repository_id).fetch_optional(&mut **tx).await.map_err(db)?;
    let git = git
        .map(|row| {
            Ok::<_, ProjectFailure>(ProjectGitSelectionFacts {
                state: match row.try_get::<&str, _>("state").map_err(internal)? {
                    "pending" => GitConnectionState::Pending,
                    "active" => GitConnectionState::Active,
                    "invalid" => GitConnectionState::Invalid,
                    "removed" => GitConnectionState::Removed,
                    _ => return Err(internal(())),
                },
                health: crate::github_connections::health(
                    row.try_get("health").map_err(internal)?,
                )?,
                invalidated: row
                    .try_get::<Option<time::OffsetDateTime>, _>("invalidated_at")
                    .map_err(internal)?
                    .is_some(),
                archived: row.try_get("archived").map_err(internal)?,
                disabled: row.try_get("disabled").map_err(internal)?,
            })
        })
        .transpose()?;
    Ok((
        plane,
        git.is_some_and(ProjectGitSelectionFacts::selectable),
        git.is_some_and(ProjectGitSelectionFacts::ready),
    ))
}
