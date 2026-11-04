use super::execution::admitted;
use crate::{
    PostgresPersistence,
    projects::{Tx, audit},
};
use linex_application::{
    TenancyFailure,
    connections::limiter::{self, Admission, RatePolicy, RateState, RequestPriority, Reservation},
    git_connections::{PermissionLevel, PermissionRequirement, RepositoryPermission},
    ports::providers::{CommitId, ProviderFailure, RateObservation, RefName},
    project_setup::{
        git::GitSetupResult,
        service::{SetupAuthority, SetupFailureCode, SetupLease},
    },
};
use linex_domain::UtcTimestamp;
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;
fn db(_: sqlx::Error) -> TenancyFailure {
    TenancyFailure::Unavailable
}
fn invalid<T>(_: T) -> TenancyFailure {
    TenancyFailure::Internal
}
async fn load(
    tx: &mut Tx<'_>,
    l: &SetupLease,
) -> Result<(RateState, UtcTimestamp), TenancyFailure> {
    let row=sqlx::query("SELECT remaining,resets_at,blocked_until,generation,clock_timestamp() AS observed_at FROM linex.github_installation_budgets WHERE app_id=$1 AND installation_id=$2 FOR UPDATE").bind(l.binding.github_app_id).bind(l.binding.github_scope.namespace.as_str().parse::<i64>().map_err(invalid)?).fetch_one(&mut **tx).await.map_err(db)?;
    let ts = |field| {
        UtcTimestamp::from_offset_datetime(row.try_get(field).map_err(invalid)?).map_err(invalid)
    };
    Ok((
        RateState {
            remaining: u32::try_from(row.try_get::<i32, _>("remaining").map_err(invalid)?)
                .map_err(invalid)?,
            resets_at: ts("resets_at")?,
            blocked_until: ts("blocked_until")?,
            generation: row.try_get("generation").map_err(invalid)?,
        },
        ts("observed_at")?,
    ))
}
async fn save(tx: &mut Tx<'_>, l: &SetupLease, state: RateState) -> Result<(), TenancyFailure> {
    let updated=sqlx::query("UPDATE linex.github_installation_budgets SET remaining=$3,resets_at=$4,blocked_until=$5,generation=$6 WHERE app_id=$1 AND installation_id=$2").bind(l.binding.github_app_id).bind(l.binding.github_scope.namespace.as_str().parse::<i64>().map_err(invalid)?).bind(i32::try_from(state.remaining).map_err(invalid)?).bind(state.resets_at.as_offset_datetime()).bind(state.blocked_until.as_offset_datetime()).bind(state.generation).execute(&mut **tx).await.map_err(db)?.rows_affected();
    if updated != 1 {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(())
}
pub(super) async fn admit(
    p: &PostgresPersistence,
    a: SetupAuthority,
    l: SetupLease,
    policy: RatePolicy,
) -> Result<Admission, TenancyFailure> {
    let (mut tx, access) = admitted(p, &a, &l).await?;
    let (mut state, now) = load(&mut tx, &l).await?;
    let result = limiter::reserve(&mut state, policy, now, RequestPriority::Routine)?;
    save(&mut tx, &l, state).await?;
    if matches!(result, Admission::Reserved(_)) {
        audit(&mut tx,&access,l.binding.project_id,"project.setup.credential_use",None,Some(json!({"connection_id":l.binding.github_connection_id,"operation_id":l.operation_id,"provider":"git"}))).await.map_err(super::failure)?;
    }
    tx.commit().await.map_err(db)?;
    Ok(result)
}
pub(super) async fn observe(
    p: &PostgresPersistence,
    a: SetupAuthority,
    l: SetupLease,
    reservation: Reservation,
    rate: RateObservation,
    throttled: bool,
) -> Result<(), TenancyFailure> {
    let (mut tx, _) = admitted(p, &a, &l).await?;
    let (mut state, now) = load(&mut tx, &l).await?;
    limiter::observe(&mut state, reservation, &rate, throttled, now)?;
    save(&mut tx, &l, state).await?;
    tx.commit().await.map_err(db)
}
pub(super) fn encode(
    result: Option<Result<GitSetupResult, ProviderFailure>>,
) -> (Option<String>, Option<&'static str>) {
    match result {
        Some(Ok(result))=>(Some(json!({"reference":result.reference.as_str(),"commit":result.commit.as_str(),"archived":result.archived,"disabled":result.disabled,"ruleset_signatures_required":result.ruleset_signatures_required,"missing_permissions":result.missing_permissions.into_iter().map(|p|json!({"permission":p.permission.as_str(),"level":match p.level {PermissionLevel::Read=>"read",PermissionLevel::Write=>"write"}})).collect::<Vec<_>>()}).to_string()),None),
        Some(Err(error))=>(None,linex_application::project_setup::policy::completion(Some(&error),None,1).error.map(SetupFailureCode::as_str)),
        None=>(None,Some("unavailable")),
    }
}
#[derive(Deserialize)]
struct Stored {
    reference: String,
    commit: String,
    archived: bool,
    disabled: bool,
    ruleset_signatures_required: bool,
    missing_permissions: Vec<Permission>,
}
#[derive(Deserialize)]
struct Permission {
    permission: String,
    level: String,
}
pub(super) fn decode(value: Option<String>) -> Result<Option<GitSetupResult>, TenancyFailure> {
    let Some(value) = value else {
        return Ok(None);
    };
    let value: Stored = serde_json::from_str(&value).map_err(invalid)?;
    let missing_permissions = value
        .missing_permissions
        .into_iter()
        .map(|p| {
            Ok(PermissionRequirement {
                permission: match p.permission.as_str() {
                    "metadata" => RepositoryPermission::Metadata,
                    "contents" => RepositoryPermission::Contents,
                    "pull_requests" => RepositoryPermission::PullRequests,
                    "issues" => RepositoryPermission::Issues,
                    "checks" => RepositoryPermission::Checks,
                    "commit_statuses" => RepositoryPermission::CommitStatuses,
                    "actions" => RepositoryPermission::Actions,
                    "workflows" => RepositoryPermission::Workflows,
                    _ => return Err(TenancyFailure::Internal),
                },
                level: match p.level.as_str() {
                    "read" => PermissionLevel::Read,
                    "write" => PermissionLevel::Write,
                    _ => return Err(TenancyFailure::Internal),
                },
            })
        })
        .collect::<Result<Vec<_>, TenancyFailure>>()?;
    Ok(Some(GitSetupResult {
        reference: RefName::new(value.reference).map_err(invalid)?,
        commit: CommitId::new(value.commit).map_err(invalid)?,
        archived: value.archived,
        disabled: value.disabled,
        ruleset_signatures_required: value.ruleset_signatures_required,
        missing_permissions,
    }))
}
pub(super) fn decode_error(
    value: Option<&str>,
) -> Result<Option<SetupFailureCode>, TenancyFailure> {
    use SetupFailureCode as E;
    Ok(match value {
        None => None,
        Some("permission_missing") => Some(E::PermissionMissing),
        Some("resource_missing") => Some(E::ResourceMissing),
        Some("rate_limited") => Some(E::RateLimited),
        Some("unavailable") => Some(E::Unavailable),
        Some("invalid_response") => Some(E::InvalidResponse),
        _ => return Err(TenancyFailure::Internal),
    })
}
