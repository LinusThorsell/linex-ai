//! Structurally separated project projections.

use linex_domain::{ProjectId, ProjectLifecycle, ProjectName, Revision, UtcTimestamp};

/// Operational project data safe for every authorized Viewer.
///
/// Source-bearing fields cannot be hidden here because this type has no such
/// fields. Persistence queries producing it must use the Viewer capability.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewerProjectProjection {
    pub project_id: ProjectId,
    pub name: ProjectName,
    pub lifecycle: ProjectLifecycle,
    pub revision: Revision,
    pub created_at: UtcTimestamp,
}

/// Developer-or-higher project projection.
///
/// It is intentionally a distinct type even while the M2.4 project root has
/// only operational columns. Later source fields may be added here, never to
/// [`ViewerProjectProjection`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeveloperProjectProjection {
    pub project_id: ProjectId,
    pub created_at: UtcTimestamp,
}

/// A Viewer projection cannot be reused where source authorization is needed.
///
/// ```compile_fail,E0308
/// use linex_application::{DeveloperProjectProjection, ViewerProjectProjection};
/// fn source(_: DeveloperProjectProjection) {}
/// fn wrong(value: ViewerProjectProjection) { source(value); }
/// ```
const _: () = ();
