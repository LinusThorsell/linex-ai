//! Applicable Git repository-read contract shared by the general Git port and
//! installation metadata reads. This invokes the supplied real read future; it
//! supplies no paginator, provider implementation, or collaboration behavior.
use linex_application::ports::providers::{
    ExternalId, Observation, Operation, ProviderKind, ProviderResult, RefName, Resource,
    VersionLabel,
};
use std::future::Future;

pub struct ReadExpectation {
    pub resource: Resource,
    pub default_ref: Option<RefName>,
    pub operation: Operation,
    pub request_id: Option<ExternalId>,
    pub requested_version: Option<VersionLabel>,
    pub observed_version: Option<VersionLabel>,
}

pub async fn repository_read<T>(
    read: impl Future<Output = ProviderResult<T>>,
    expected: &ReadExpectation,
    project: fn(&T) -> (&Resource, Option<&RefName>),
) -> Result<Observation<T>, &'static str> {
    let result = read
        .await
        .map_err(|_| "repository read unexpectedly failed")?;
    let (resource, default_ref) = project(&result.value);
    if resource != &expected.resource || default_ref != expected.default_ref.as_ref() {
        return Err("repository identity, scope or default reference changed");
    }
    let metadata = &result.metadata;
    if metadata.provider != ProviderKind::Git
        || metadata.operation != expected.operation
        || metadata.request_id != expected.request_id
    {
        return Err("repository read metadata identity lost");
    }
    if metadata.requested_version != expected.requested_version
        || metadata.observed_version != expected.observed_version
    {
        return Err("repository read version lost or fabricated");
    }
    Ok(result)
}
