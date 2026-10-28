//! Bounded safe provider selection projections; no credential-bearing relation.
pub(crate) const GITHUB_CHOICES_QUERY: &str = "SELECT c.id AS connection_id,c.display_name AS connection_name,r.external_id::text AS external_id,r.display_name,NULL::uuid AS discovery_id,NULL::text AS workspace_slug FROM linex.github_connections c JOIN LATERAL (SELECT r.external_id,r.display_name FROM linex.github_repositories r WHERE r.organization_id=$1 AND r.connection_id=c.id AND r.invalidated_at IS NULL AND r.health NOT IN ('removed','verification_required','forbidden') AND ($2::uuid IS NULL OR (r.connection_id,r.external_id)>($2,$3)) ORDER BY r.external_id LIMIT $4) r ON true WHERE c.organization_id=$1 AND c.state='active' AND c.removed_at IS NULL AND ($2::uuid IS NULL OR c.id>=$2) ORDER BY c.id,r.external_id LIMIT $4";
pub(crate) const PLANE_CHOICES_QUERY: &str = "SELECT c.id AS connection_id,c.display_name AS connection_name,o.id AS discovery_id,o.workspace_slug,d.external_id,d.display_name FROM linex.plane_connections c JOIN LATERAL (SELECT id,workspace_slug FROM linex.plane_connection_operations o WHERE o.organization_id=c.organization_id AND o.connection_id=c.id AND o.kind='discover' AND o.state='succeeded' AND o.complete AND o.connection_revision=c.revision AND o.credential_version_id=c.current_version_id AND o.workspace_slug=c.workspace_slug ORDER BY sequence DESC LIMIT 1) o ON true JOIN linex.plane_discovered_projects d ON d.organization_id=c.organization_id AND d.connection_id=c.id AND d.operation_id=o.id WHERE c.organization_id=$1 AND c.removed_at IS NULL AND ($2::uuid IS NULL OR (c.id,d.external_id)>($2,$3)) ORDER BY c.id,d.external_id LIMIT $4";

use super::{Access, ProjectFailure, ProjectId, Tx, begin, db, internal, load, summary};
use linex_application::{
    Page,
    projects::{ProjectChoiceKind, ProjectChoicePosition, ProjectProviderChoice},
};
use linex_domain::{ConnectionOperationId, ProviderConnectionId};
use sqlx::Row;

impl crate::PostgresPersistence {
    pub(super) async fn project_choices(
        &self,
        access: Access,
        id: ProjectId,
        kind: ProjectChoiceKind,
        after: Option<ProjectChoicePosition>,
        limit: u16,
    ) -> Result<Page<ProjectProviderChoice>, ProjectFailure> {
        if !(1..=100).contains(&limit) {
            return Err(linex_application::TenancyFailure::InvalidInput.into());
        }
        let mut tx = begin(self, &access, Some(id), false).await?;
        let project = summary(&load(&mut tx, access.org()?, id).await?)?;
        if !project.lifecycle.permits_ordinary_read() {
            return Err(linex_application::TenancyFailure::NotFound.into());
        }
        let result = query(&mut tx, access.org()?, kind, after, limit).await?;
        if access.admin() {
            super::audit(&mut tx,&access,id,"project.read_as_admin",None,Some(serde_json::json!({"result_count":result.items.len(),"projection":"provider_choices"}))).await?;
        }
        tx.commit().await.map_err(db)?;
        Ok(result)
    }
}
async fn query(
    tx: &mut Tx<'_>,
    org: linex_domain::OrganizationId,
    kind: ProjectChoiceKind,
    after: Option<ProjectChoicePosition>,
    limit: u16,
) -> Result<Page<ProjectProviderChoice>, ProjectFailure> {
    let connection = after.as_ref().map(|p| p.connection_id.as_uuid());
    let external = after.as_ref().map(|p| p.external_id.as_str());
    let rows = match kind {
        ProjectChoiceKind::Plane => sqlx::query(PLANE_CHOICES_QUERY)
            .bind(org.as_uuid())
            .bind(connection)
            .bind(external)
            .bind(i32::from(limit) + 1)
            .fetch_all(&mut **tx)
            .await
            .map_err(db)?,
        ProjectChoiceKind::GitHub => {
            let number = external
                .map(|s| {
                    s.parse::<i64>()
                        .map_err(|_| linex_application::TenancyFailure::InvalidInput)
                })
                .transpose()?;
            sqlx::query(GITHUB_CHOICES_QUERY)
                .bind(org.as_uuid())
                .bind(connection)
                .bind(number)
                .bind(i32::from(limit) + 1)
                .fetch_all(&mut **tx)
                .await
                .map_err(db)?
        }
    };
    let has_more = rows.len() > usize::from(limit);
    let items = rows
        .iter()
        .take(usize::from(limit))
        .map(|row| {
            Ok(ProjectProviderChoice {
                connection_id: ProviderConnectionId::from_uuid(
                    row.try_get("connection_id").map_err(internal)?,
                )
                .map_err(internal)?,
                connection_name: row.try_get("connection_name").map_err(internal)?,
                external_id: row.try_get("external_id").map_err(internal)?,
                display_name: row.try_get("display_name").map_err(internal)?,
                plane_discovery_id: row
                    .try_get::<Option<uuid::Uuid>, _>("discovery_id")
                    .map_err(internal)?
                    .map(ConnectionOperationId::from_uuid)
                    .transpose()
                    .map_err(internal)?,
                plane_workspace: row.try_get("workspace_slug").map_err(internal)?,
            })
        })
        .collect::<Result<Vec<_>, ProjectFailure>>()?;
    Ok(Page { items, has_more })
}
