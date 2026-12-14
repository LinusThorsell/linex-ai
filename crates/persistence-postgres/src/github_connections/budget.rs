//! Shared, row-locked budgets selected from a currently authorized operation.
use super::{
    Admission, ConnectionAuthority, GitLease, GitOperationKind, InstallationRequestTarget,
    PostgresPersistence, RateObservation, RatePolicy, Reservation, ResourceScope, TenancyFailure,
    Tx, begin, internal, ts, unavailable, validate_lease,
};
use linex_application::connections::limiter::{self, RateState, RequestPriority};
use linex_application::git_connections::state::validate_request_binding;
use linex_domain::UtcTimestamp;
use sqlx::Row;

#[derive(Clone, Copy)]
pub(super) enum BudgetScope {
    AppUser { app: i64, user: i64 },
    Installation { app: i64, installation: i64 },
}

impl From<&GitLease> for BudgetScope {
    fn from(lease: &GitLease) -> Self {
        match lease.kind {
            GitOperationKind::Authorization => Self::AppUser {
                app: lease.app_id,
                user: lease.github_user_id,
            },
            GitOperationKind::RepositoryInspection(_) => Self::Installation {
                app: lease.app_id,
                installation: lease.installation_id,
            },
        }
    }
}

pub(super) async fn initialize_app_user(
    tx: &mut Tx<'_>,
    app: i64,
    user: i64,
) -> Result<(), TenancyFailure> {
    sqlx::query(
        "INSERT INTO linex.github_app_user_budgets
        (app_id,github_user_id,remaining,resets_at,blocked_until,generation)
        VALUES ($1,$2,0,clock_timestamp(),clock_timestamp(),0) ON CONFLICT DO NOTHING",
    )
    .bind(app)
    .bind(user)
    .execute(&mut **tx)
    .await
    .map_err(unavailable)?;
    Ok(())
}

pub(super) async fn load(
    tx: &mut Tx<'_>,
    scope: BudgetScope,
) -> Result<(RateState, UtcTimestamp), TenancyFailure> {
    let (query, app, id) = match scope {
        BudgetScope::AppUser { app, user } => (
            sqlx::query(
                "SELECT remaining,resets_at,blocked_until,generation,clock_timestamp() AS observed_at FROM linex.github_app_user_budgets WHERE app_id=$1 AND github_user_id=$2 FOR UPDATE",
            ),
            app,
            user,
        ),
        BudgetScope::Installation { app, installation } => (
            sqlx::query(
                "SELECT remaining,resets_at,blocked_until,generation,clock_timestamp() AS observed_at FROM linex.github_installation_budgets WHERE app_id=$1 AND installation_id=$2 FOR UPDATE",
            ),
            app,
            installation,
        ),
    };
    let r = query
        .bind(app)
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .map_err(unavailable)?;
    Ok((
        RateState {
            remaining: u32::try_from(r.try_get::<i32, _>("remaining").map_err(internal)?)
                .map_err(internal)?,
            resets_at: ts(&r, "resets_at")?,
            blocked_until: ts(&r, "blocked_until")?,
            generation: r.try_get("generation").map_err(internal)?,
        },
        ts(&r, "observed_at")?,
    ))
}
pub(super) async fn save(
    tx: &mut Tx<'_>,
    scope: BudgetScope,
    s: RateState,
) -> Result<(), TenancyFailure> {
    let (query, app, id) = match scope {
        BudgetScope::AppUser { app, user } => (
            sqlx::query(
                "UPDATE linex.github_app_user_budgets SET remaining=$3,resets_at=$4,blocked_until=$5,generation=$6 WHERE app_id=$1 AND github_user_id=$2",
            ),
            app,
            user,
        ),
        BudgetScope::Installation { app, installation } => (
            sqlx::query(
                "UPDATE linex.github_installation_budgets SET remaining=$3,resets_at=$4,blocked_until=$5,generation=$6 WHERE app_id=$1 AND installation_id=$2",
            ),
            app,
            installation,
        ),
    };
    query
        .bind(app)
        .bind(id)
        .bind(i32::try_from(s.remaining).map_err(internal)?)
        .bind(s.resets_at.as_offset_datetime())
        .bind(s.blocked_until.as_offset_datetime())
        .bind(s.generation)
        .execute(&mut **tx)
        .await
        .map_err(unavailable)?;
    Ok(())
}
pub(super) async fn recheck(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    l: GitLease,
    scope: &ResourceScope,
    target: &InstallationRequestTarget,
) -> Result<(), TenancyFailure> {
    validate_request_binding(&a, &l, scope, target)?;
    let mut tx = begin(p, &a).await?;
    validate_lease(&mut tx, &a, &l).await?;
    tx.commit().await.map_err(unavailable)
}
pub(super) async fn admit(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    l: GitLease,
    scope: &ResourceScope,
    target: &InstallationRequestTarget,
    policy: RatePolicy,
) -> Result<Admission, TenancyFailure> {
    validate_request_binding(&a, &l, scope, target)?;
    let mut tx = begin(p, &a).await?;
    validate_lease(&mut tx, &a, &l).await?;
    let (mut state, now) = load(&mut tx, BudgetScope::from(&l)).await?;
    let admission = limiter::reserve(&mut state, policy, now, RequestPriority::Routine)?;
    save(&mut tx, BudgetScope::from(&l), state).await?;
    tx.commit().await.map_err(unavailable)?;
    Ok(admission)
}
pub(super) async fn observe(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    l: GitLease,
    r: Reservation,
    rate: RateObservation,
    throttled: bool,
) -> Result<(), TenancyFailure> {
    let mut tx = begin(p, &a).await?;
    validate_lease(&mut tx, &a, &l).await?;
    let (mut state, now) = load(&mut tx, BudgetScope::from(&l)).await?;
    limiter::observe(&mut state, r, &rate, throttled, now)?;
    save(&mut tx, BudgetScope::from(&l), state).await?;
    tx.commit().await.map_err(unavailable)
}
pub(super) async fn retry_deadline(
    tx: &mut Tx<'_>,
    l: &GitLease,
) -> Result<UtcTimestamp, TenancyFailure> {
    let (state, now) = load(tx, BudgetScope::from(l)).await?;
    Ok(state
        .blocked_until
        .max(if state.remaining == 0 {
            state.resets_at
        } else {
            now
        })
        .max(now))
}
