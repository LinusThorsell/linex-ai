//! Short authorized setup transactions; no provider call occurs in this module.
mod execution;
mod git;
mod ingestion;
mod ingress;
mod operations;
mod overview;
mod webhook;
use super::{Access, ProjectFailure};
pub(crate) use git::decode as decode_git_setup;
use linex_application::{TenancyFailure, project_setup::service::SetupAuthority};
pub(crate) use operations::current as current_setup;
pub(crate) use overview::decode_catalog;
pub(crate) use overview::observed_trigger_for_existing_task;
pub(crate) use overview::overview as stored_setup;

fn failure(value: ProjectFailure) -> TenancyFailure {
    match value {
        ProjectFailure::Tenancy(value) => value,
        ProjectFailure::Policy(linex_domain::ProjectPolicyError::RevisionConflict) => {
            TenancyFailure::RevisionConflict
        }
        _ => TenancyFailure::Internal,
    }
}
fn access(authority: SetupAuthority) -> Access {
    match authority {
        SetupAuthority::Project(grant) => Access::Configure(grant),
        SetupAuthority::Administrator {
            context, reason, ..
        } => Access::Admin(context, reason),
    }
}
pub(super) async fn enrich_readiness(
    tx: &mut super::Tx<'_>,
    project: &linex_application::projects::ProjectSummary,
    blockers: &mut Vec<linex_application::projects::ProjectReadinessBlocker>,
    ingestion_available: bool,
) -> Result<(), ProjectFailure> {
    let report = overview::overview(
        tx,
        project.organization_id,
        project.id,
        project.revision,
        ingestion_available,
    )
    .await
    .map_err(ProjectFailure::from)?;
    linex_application::project_setup::apply_setup_readiness(blockers, &report);
    Ok(())
}
