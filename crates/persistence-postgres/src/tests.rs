use std::{borrow::Cow, time::Duration};

use linex_application::{
    IdentityRepository, NormalizedProviderIdentity, OAuthAttemptCreate, OAuthAttemptStore,
    OAuthCallbackFinalizer, OAuthCompletionOutcome, OAuthCompletionStore, OAuthFailureFinalization,
    OAuthLoginFinalization, PreAuthRateLimiter, ProtocolSecret, RetryAfterSeconds, SessionStore,
};
use linex_domain::{
    CorrelationId, DisplayName, GitHubLogin, GitHubUserId, OAuthAttemptId, OrganizationId,
    SessionId, UserId, VerifiedEmail, VerifiedEmailSnapshot, VerifiedEmailStatus,
};
use sqlx::{
    Connection, Executor, PgConnection, SqlSafeStr,
    migrate::{Migration, MigrationType, Migrator},
};

use crate::{
    ConnectionSecurity, MigrationDatabaseOptions, PersistenceErrorKind, PostgresMigrator,
    PostgresPersistence, ReadinessState, RuntimeDatabaseOptions, RuntimePoolConfig,
    compatibility::verify_history, context::begin_test_context, migrations::embedded_migrator,
};

#[test]
fn connection_options_are_redacted_and_endpoint_comparison_is_driver_parsed() {
    let runtime_url =
        "postgresql://runtime:synthetic-runtime-canary@localhost:5432/linex?sslmode=disable"; // ggignore
    let migration_url =
        "postgresql://migration:synthetic-migration-canary@localhost:5432/linex?sslmode=disable"; // ggignore
    let runtime = RuntimeDatabaseOptions::parse(runtime_url, ConnectionSecurity::Local).unwrap();
    let migration =
        MigrationDatabaseOptions::parse(migration_url, ConnectionSecurity::Local).unwrap();
    let runtime_debug = format!("{runtime:?}");
    let migration_debug = format!("{migration:?}");
    assert!(!runtime_debug.contains("synthetic"));
    assert!(!migration_debug.contains("synthetic"));
    assert!(runtime.same_endpoint(&migration));
}

#[test]
fn production_options_force_driver_verify_full() {
    let runtime = RuntimeDatabaseOptions::parse(
        "postgresql://runtime:synthetic@database.invalid/linex?sslmode=disable",
        ConnectionSecurity::Production,
    )
    .unwrap();
    let migration = MigrationDatabaseOptions::parse(
        "postgresql://migration:synthetic@database.invalid/linex?sslmode=disable",
        ConnectionSecurity::Production,
    )
    .unwrap();
    assert!(matches!(
        runtime.connect().get_ssl_mode(),
        sqlx::postgres::PgSslMode::VerifyFull
    ));
    assert!(matches!(
        migration.connect().get_ssl_mode(),
        sqlx::postgres::PgSslMode::VerifyFull
    ));
}

#[test]
fn option_failures_and_persistence_errors_are_value_free() {
    let canary = "synthetic-secret-host-canary";
    let error = RuntimeDatabaseOptions::parse(canary, ConnectionSecurity::Production).unwrap_err();
    for rendered in [format!("{error}"), format!("{error:?}")] {
        assert!(!rendered.contains(canary));
        assert!(!rendered.contains("URL"));
    }
}

fn required_test_url(name: &str) -> String {
    std::env::var(name)
        .unwrap_or_else(|_| panic!("{name} must be supplied by the PostgreSQL harness"))
}

fn runtime_options(url: &str) -> RuntimeDatabaseOptions {
    RuntimeDatabaseOptions::parse(url, ConnectionSecurity::Production).unwrap()
}

fn migration_options(url: &str) -> MigrationDatabaseOptions {
    MigrationDatabaseOptions::parse(url, ConnectionSecurity::Production).unwrap()
}

async fn migration_connection(url: &str) -> PgConnection {
    PgConnection::connect_with(migration_options(url).connect())
        .await
        .expect("synthetic migration connection must succeed")
}

async fn reset_schema(url: &str) {
    let mut connection = migration_connection(url).await;
    connection
        .execute("DROP SCHEMA IF EXISTS linex CASCADE")
        .await
        .expect("migration owner must reset its exact disposable schema");
}

async fn migrate(runtime_url: &str, migration_url: &str) {
    PostgresMigrator::new(
        migration_options(migration_url),
        runtime_options(runtime_url),
    )
    .migrate()
    .await
    .expect("migration must succeed");
}

fn provider_identity(
    github_user_id: i64,
    login: &str,
    email: Option<(&str, bool)>,
) -> NormalizedProviderIdentity {
    let emails = email.map_or_else(Vec::new, |(value, primary)| {
        vec![VerifiedEmail::new(value.to_owned(), primary).unwrap()]
    });
    NormalizedProviderIdentity {
        github_user_id: GitHubUserId::new(github_user_id).unwrap(),
        login: GitHubLogin::new(login.to_owned()).unwrap(),
        display_name: DisplayName::new("Synthetic Person").unwrap(),
        verified_emails: VerifiedEmailSnapshot::new(emails).unwrap(),
    }
}

fn custom_migrator(schema: &'static str, table: &'static str, sql: &'static str) -> Migrator {
    let mut migrator = Migrator::with_migrations(vec![Migration::new(
        1,
        Cow::Borrowed("synthetic integration migration"),
        MigrationType::Simple,
        sql.into_sql_str(),
        false,
    )]);
    migrator.create_schema(schema);
    migrator.dangerous_set_table_name(table);
    migrator
}

async fn assert_context_cleared(persistence: &PostgresPersistence) {
    let values = sqlx::query_as::<_, (String, String, String, String, String, String)>(
        "SELECT current_setting('linex.context_mode'), current_setting('linex.organization_id'), \
         current_setting('linex.user_id'), current_setting('linex.system_actor'), \
         current_setting('linex.platform_admin_id'), current_setting('linex.correlation_id')",
    )
    .fetch_one(persistence.test_pool())
    .await
    .unwrap();
    assert_eq!(
        values,
        (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        )
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires the pinned disposable PostgreSQL harness"]
#[allow(
    clippy::too_many_lines,
    reason = "one enumerated entry point lets the harness prove nonzero database coverage"
)]
async fn postgres_m2_1_contract() {
    let runtime_url = required_test_url("LINEX_TEST_DATABASE_RUNTIME_URL");
    let migration_url = required_test_url("LINEX_TEST_DATABASE_MIGRATION_URL");

    // Clean migration, idempotent rerun, and version-2 upgrade boundary.
    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
    migrate(&runtime_url, &migration_url).await;
    let persistence = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(1).unwrap(),
    )
    .unwrap();
    assert_eq!(persistence.readiness().await, ReadinessState::Ready);
    persistence.close().await;

    reset_schema(&migration_url).await;
    let mut migration = migration_connection(&migration_url).await;
    embedded_migrator().run_to(2, &mut migration).await.unwrap();
    let versions: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM linex._sqlx_migrations ORDER BY version")
            .fetch_all(&mut migration)
            .await
            .unwrap();
    assert_eq!(versions, [1, 2]);
    drop(migration);
    let pending = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(1).unwrap(),
    )
    .unwrap();
    assert!(matches!(
        pending.readiness().await,
        ReadinessState::NotReady(_)
    ));
    pending.close().await;
    migrate(&runtime_url, &migration_url).await;

    // Role ownership and effective least privilege.
    let same_identity_error = PostgresMigrator::new(
        migration_options(&migration_url),
        runtime_options(&migration_url),
    )
    .migrate()
    .await
    .unwrap_err();
    assert_eq!(
        same_identity_error.kind(),
        PersistenceErrorKind::InsecureRole
    );

    let mut migration = migration_connection(&migration_url).await;
    let owners_are_migration: bool = sqlx::query_scalar(
        "SELECT bool_and(pg_catalog.pg_get_userbyid(class.relowner) = current_user) \
         FROM pg_catalog.pg_class class JOIN pg_catalog.pg_namespace namespace \
         ON namespace.oid = class.relnamespace WHERE namespace.nspname = 'linex'",
    )
    .fetch_one(&mut migration)
    .await
    .unwrap();
    assert!(owners_are_migration);

    let mut runtime = PgConnection::connect_with(runtime_options(&runtime_url).connect())
        .await
        .unwrap();
    let roles_are_distinct: bool = sqlx::query_scalar(
        "SELECT current_user <> (SELECT pg_catalog.pg_get_userbyid(nspowner) \
         FROM pg_catalog.pg_namespace WHERE nspname = 'linex')",
    )
    .fetch_one(&mut runtime)
    .await
    .unwrap();
    assert!(roles_are_distinct);
    let runtime_attributes = sqlx::query_as::<_, (bool, bool, bool, bool, bool, bool, bool)>(
        "SELECT rolcanlogin, rolsuper, rolcreatedb, rolcreaterole, rolreplication, \
         rolbypassrls, rolinherit FROM pg_catalog.pg_roles WHERE rolname = current_user",
    )
    .fetch_one(&mut runtime)
    .await
    .unwrap();
    assert_eq!(
        runtime_attributes,
        (true, false, false, false, false, false, true)
    );
    for forbidden in [
        "CREATE TABLE linex.forbidden(value integer)",
        "ALTER TABLE linex.organizations ADD COLUMN forbidden integer",
        "DROP TABLE linex.organizations",
        "TRUNCATE TABLE linex.organizations",
        "ALTER TABLE linex.organizations DISABLE ROW LEVEL SECURITY",
        "CREATE ROLE linex_forbidden",
        "CREATE DATABASE linex_forbidden",
        "SET ROLE linex_runtime",
    ] {
        assert!(
            runtime.execute(forbidden).await.is_err(),
            "runtime unexpectedly executed {forbidden}"
        );
    }
    let migration_role: String = sqlx::query_scalar("SELECT current_user::text")
        .fetch_one(&mut migration)
        .await
        .unwrap();
    assert!(
        sqlx::query("SELECT pg_catalog.set_config('role', $1, false)")
            .bind(migration_role)
            .execute(&mut runtime)
            .await
            .is_err()
    );

    // Global pre-auth identity, one-time protocol, and minimal session behavior.
    let auth_persistence = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(4).unwrap(),
    )
    .unwrap();
    let (first, concurrent) = tokio::join!(
        auth_persistence.resolve_and_refresh(provider_identity(
            4_242_424,
            "first-login",
            Some(("First@EXAMPLE.invalid", true)),
        )),
        auth_persistence.resolve_and_refresh(provider_identity(
            4_242_424,
            "concurrent-login",
            Some(("first@example.invalid", true)),
        )),
    );
    let first = first.unwrap();
    let concurrent = concurrent.unwrap();
    assert_eq!(first.user_id, concurrent.user_id);
    let identity_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM linex.github_identities WHERE github_user_id = 4242424",
    )
    .fetch_one(auth_persistence.test_pool())
    .await
    .unwrap();
    assert_eq!(identity_count, 1);

    let refreshed = auth_persistence
        .resolve_and_refresh(provider_identity(
            4_242_424,
            "renamed-login",
            Some(("Renamed@BÜCHER.example", true)),
        ))
        .await
        .unwrap();
    assert_eq!(refreshed.user_id, first.user_id);
    let snapshot: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT original_email, normalized_email, is_primary \
         FROM linex.github_verified_emails WHERE user_id = $1",
    )
    .bind(first.user_id.as_uuid())
    .fetch_all(&mut migration)
    .await
    .unwrap();
    assert_eq!(
        snapshot,
        vec![(
            "Renamed@BÜCHER.example".to_owned(),
            "renamed@xn--bcher-kva.example".to_owned(),
            true,
        )]
    );
    let missing = auth_persistence
        .resolve_and_refresh(provider_identity(4_242_424, "renamed-again", None))
        .await
        .unwrap();
    assert_eq!(missing.verified_email_status, VerifiedEmailStatus::Missing);
    let email_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM linex.github_verified_emails WHERE user_id = $1")
            .bind(first.user_id.as_uuid())
            .fetch_one(&mut migration)
            .await
            .unwrap();
    assert_eq!(email_count, 0);
    let attempt_id = OAuthAttemptId::generate();
    OAuthAttemptStore::create(
        &auth_persistence,
        OAuthAttemptCreate {
            id: attempt_id,
            state_hash: [0x11; 32],
            browser_binding_hash: [0x22; 32],
            pkce_verifier: ProtocolSecret::new(vec![b'A'; 43]),
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        auth_persistence.claim([0x11; 32], [0x23; 32]).await,
        Err(linex_application::AuthFailure::InvalidFlow)
    ));
    let claim = auth_persistence
        .claim([0x11; 32], [0x22; 32])
        .await
        .unwrap();
    assert_eq!(claim.id, attempt_id);
    assert_eq!(claim.pkce_verifier.expose(), &[b'A'; 43]);
    assert!(
        auth_persistence
            .claim([0x11; 32], [0x22; 32])
            .await
            .is_err()
    );
    let secrets_cleared: bool = sqlx::query_scalar(
        "SELECT state_hash IS NULL AND browser_binding_hash IS NULL AND pkce_verifier IS NULL \
         FROM linex.oauth_authorization_attempts WHERE id = $1",
    )
    .bind(attempt_id.as_uuid())
    .fetch_one(auth_persistence.test_pool())
    .await
    .unwrap();
    assert!(secrets_cleared);
    auth_persistence
        .finalize_failure(OAuthFailureFinalization {
            attempt_id,
            outcome: OAuthCompletionOutcome::InvalidFlow,
            completion_verifier_hash: [0x54; 32],
            request_id: CorrelationId::generate(),
        })
        .await
        .unwrap();

    let expired_attempt_id = OAuthAttemptId::generate();
    OAuthAttemptStore::create(
        &auth_persistence,
        OAuthAttemptCreate {
            id: expired_attempt_id,
            state_hash: [0x33; 32],
            browser_binding_hash: [0x44; 32],
            pkce_verifier: ProtocolSecret::new(vec![b'B'; 43]),
        },
    )
    .await
    .unwrap();
    sqlx::query(
        "UPDATE linex.oauth_authorization_attempts \
         SET created_at = transaction_timestamp() - interval '11 minutes', \
             expires_at = transaction_timestamp() - interval '1 minute' WHERE id = $1",
    )
    .bind(expired_attempt_id.as_uuid())
    .execute(auth_persistence.test_pool())
    .await
    .unwrap();
    assert!(
        auth_persistence
            .claim([0x33; 32], [0x44; 32])
            .await
            .is_err()
    );
    let purge_trigger_id = OAuthAttemptId::generate();
    OAuthAttemptStore::create(
        &auth_persistence,
        OAuthAttemptCreate {
            id: purge_trigger_id,
            state_hash: [0x35; 32],
            browser_binding_hash: [0x46; 32],
            pkce_verifier: ProtocolSecret::new(vec![b'C'; 43]),
        },
    )
    .await
    .unwrap();
    let expired_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM linex.oauth_authorization_attempts WHERE id = $1")
            .bind(expired_attempt_id.as_uuid())
            .fetch_one(auth_persistence.test_pool())
            .await
            .unwrap();
    assert_eq!(expired_count, 0);

    let completion_hash = [0x55; 32];
    OAuthCompletionStore::create(
        &auth_persistence,
        completion_hash,
        OAuthCompletionOutcome::Authenticated,
        CorrelationId::generate(),
    )
    .await
    .unwrap();
    let completion = auth_persistence.consume(completion_hash).await.unwrap();
    assert_eq!(completion.outcome, OAuthCompletionOutcome::Authenticated);
    assert!(auth_persistence.consume(completion_hash).await.is_err());

    let retry_completion_hash = [0x56; 32];
    OAuthCompletionStore::create(
        &auth_persistence,
        retry_completion_hash,
        OAuthCompletionOutcome::RateLimited(RetryAfterSeconds::new(37).unwrap()),
        CorrelationId::generate(),
    )
    .await
    .unwrap();
    assert_eq!(
        auth_persistence
            .consume(retry_completion_hash)
            .await
            .unwrap()
            .outcome,
        OAuthCompletionOutcome::RateLimited(RetryAfterSeconds::new(37).unwrap())
    );

    for _ in 0..10 {
        auth_persistence.check("192.0.2.81", "start").await.unwrap();
    }
    let retry_after = match auth_persistence.check("192.0.2.81", "start").await {
        Err(linex_application::AuthFailure::RateLimited(value)) => value,
        other => panic!("eleventh start request must be rate limited: {other:?}"),
    };
    assert!((1..=600).contains(&retry_after.get()));

    let prior_session_hash = [0x61; 32];
    auth_persistence
        .issue(
            SessionId::generate(),
            first.user_id,
            prior_session_hash,
            None,
        )
        .await
        .unwrap();
    let successful_attempt_id = OAuthAttemptId::generate();
    OAuthAttemptStore::create(
        &auth_persistence,
        OAuthAttemptCreate {
            id: successful_attempt_id,
            state_hash: [0x71; 32],
            browser_binding_hash: [0x72; 32],
            pkce_verifier: ProtocolSecret::new(vec![b'D'; 43]),
        },
    )
    .await
    .unwrap();
    auth_persistence
        .claim([0x71; 32], [0x72; 32])
        .await
        .unwrap();
    let final_session_hash = [0x73; 32];
    let final_completion_hash = [0x74; 32];
    let finalized = auth_persistence
        .finalize_login(OAuthLoginFinalization {
            attempt_id: successful_attempt_id,
            user_id: first.user_id,
            session_id: SessionId::generate(),
            session_verifier_hash: final_session_hash,
            previous_session_verifier_hash: Some(prior_session_hash),
            completion_verifier_hash: final_completion_hash,
            request_id: CorrelationId::generate(),
        })
        .await
        .unwrap();
    assert_eq!(finalized.user_id, first.user_id);
    assert!(
        auth_persistence
            .authenticate(prior_session_hash)
            .await
            .is_err()
    );
    assert_eq!(
        auth_persistence
            .authenticate(final_session_hash)
            .await
            .unwrap()
            .user_id,
        first.user_id
    );
    assert_eq!(
        auth_persistence
            .consume(final_completion_hash)
            .await
            .unwrap()
            .outcome,
        OAuthCompletionOutcome::Authenticated
    );
    let successful_attempt: (String, Option<uuid::Uuid>) = sqlx::query_as(
        "SELECT status, user_id FROM linex.oauth_authorization_attempts WHERE id = $1",
    )
    .bind(successful_attempt_id.as_uuid())
    .fetch_one(auth_persistence.test_pool())
    .await
    .unwrap();
    assert_eq!(successful_attempt.0, "succeeded");
    assert_eq!(successful_attempt.1, Some(first.user_id.as_uuid()));

    let rollback_attempt_id = OAuthAttemptId::generate();
    OAuthAttemptStore::create(
        &auth_persistence,
        OAuthAttemptCreate {
            id: rollback_attempt_id,
            state_hash: [0x75; 32],
            browser_binding_hash: [0x76; 32],
            pkce_verifier: ProtocolSecret::new(vec![b'E'; 43]),
        },
    )
    .await
    .unwrap();
    auth_persistence
        .claim([0x75; 32], [0x76; 32])
        .await
        .unwrap();
    let rolled_back_session_hash = [0x77; 32];
    assert!(
        auth_persistence
            .finalize_login(OAuthLoginFinalization {
                attempt_id: rollback_attempt_id,
                user_id: first.user_id,
                session_id: SessionId::generate(),
                session_verifier_hash: rolled_back_session_hash,
                previous_session_verifier_hash: Some(final_session_hash),
                completion_verifier_hash: final_completion_hash,
                request_id: CorrelationId::generate(),
            })
            .await
            .is_err()
    );
    assert!(
        auth_persistence
            .authenticate(final_session_hash)
            .await
            .is_ok()
    );
    assert!(
        auth_persistence
            .authenticate(rolled_back_session_hash)
            .await
            .is_err()
    );
    let rollback_status: String =
        sqlx::query_scalar("SELECT status FROM linex.oauth_authorization_attempts WHERE id = $1")
            .bind(rollback_attempt_id.as_uuid())
            .fetch_one(auth_persistence.test_pool())
            .await
            .unwrap();
    assert_eq!(rollback_status, "processing");

    let session_hash = [0x66; 32];
    let session = auth_persistence
        .issue(SessionId::generate(), first.user_id, session_hash, None)
        .await
        .unwrap();
    let authenticated = auth_persistence.authenticate(session_hash).await.unwrap();
    assert_eq!(authenticated, session);
    assert!(
        sqlx::query("DELETE FROM linex.sessions WHERE verifier_hash = $1")
            .bind(session_hash.as_slice())
            .execute(auth_persistence.test_pool())
            .await
            .is_err()
    );
    for invalid_bound in [0, 1001] {
        assert!(
            sqlx::query_scalar::<_, i32>("SELECT linex.purge_expired_sessions($1)")
                .bind(invalid_bound)
                .fetch_one(auth_persistence.test_pool())
                .await
                .is_err()
        );
    }
    let purge_plan = sqlx::query_scalar::<_, String>(
        "EXPLAIN (FORMAT TEXT) WITH expired AS (\
            SELECT id FROM linex.sessions \
            WHERE revoked_at IS NOT NULL \
                OR inactivity_expires_at <= transaction_timestamp() \
                OR absolute_expires_at <= transaction_timestamp() \
            ORDER BY LEAST(inactivity_expires_at, absolute_expires_at), id \
            LIMIT 1000 FOR UPDATE SKIP LOCKED\
         ) DELETE FROM linex.sessions session USING expired \
         WHERE session.id = expired.id",
    )
    .fetch_all(&mut migration)
    .await
    .unwrap()
    .join("\n");
    assert!(purge_plan.contains("Limit"));
    assert!(purge_plan.contains("LockRows"));
    sqlx::query(
        "UPDATE linex.sessions SET \
            created_at = transaction_timestamp() - interval '8 days', \
            last_seen_at = transaction_timestamp() - interval '7 days', \
            inactivity_expires_at = transaction_timestamp() - interval '1 second', \
            absolute_expires_at = transaction_timestamp() + interval '1 day' \
         WHERE verifier_hash = $1",
    )
    .bind(session_hash.as_slice())
    .execute(&mut migration)
    .await
    .unwrap();
    assert!(auth_persistence.authenticate(session_hash).await.is_err());
    auth_persistence
        .issue(SessionId::generate(), first.user_id, [0x67; 32], None)
        .await
        .unwrap();
    let expired_session_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM linex.sessions WHERE verifier_hash = $1")
            .bind(session_hash.as_slice())
            .fetch_one(auth_persistence.test_pool())
            .await
            .unwrap();
    assert_eq!(expired_session_count, 0);
    let forbidden_token_columns: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns \
         WHERE table_schema = 'linex' \
           AND column_name IN ('access_token', 'refresh_token', 'oauth_token')",
    )
    .fetch_one(auth_persistence.test_pool())
    .await
    .unwrap();
    assert_eq!(forbidden_token_columns, 0);
    auth_persistence.close().await;

    // UUIDv7 and timestamptz constraints plus all tenant/platform RLS modes.
    let persistence = PostgresPersistence::connect_lazy(
        runtime_options(&runtime_url),
        RuntimePoolConfig::new(1).unwrap(),
    )
    .unwrap();
    let organization_a = OrganizationId::generate();
    let organization_b = OrganizationId::generate();
    let administrator = UserId::generate();
    let correlation = CorrelationId::generate();
    let mut platform_global = begin_test_context(
        persistence.test_pool(),
        "platform_global",
        String::new(),
        String::new(),
        "",
        administrator.to_string(),
        correlation.to_string(),
    )
    .await
    .unwrap();
    for organization in [organization_a, organization_b] {
        sqlx::query(
            "INSERT INTO linex.organizations (id, created_at) \
             VALUES ($1::uuid, $2::timestamptz)",
        )
        .bind(organization.to_string())
        .bind("2026-09-04T02:00:00+02:00")
        .execute(&mut *platform_global)
        .await
        .unwrap();
    }
    platform_global.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    let no_context_count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.organizations")
        .fetch_one(persistence.test_pool())
        .await
        .unwrap();
    assert_eq!(no_context_count, 0);
    assert!(
        sqlx::query("INSERT INTO linex.organizations (id, created_at) VALUES ($1::uuid, now())",)
            .bind(OrganizationId::generate().to_string())
            .execute(persistence.test_pool())
            .await
            .is_err()
    );

    for (selected, hidden) in [
        (organization_a, organization_b),
        (organization_b, organization_a),
    ] {
        let mut tenant = begin_test_context(
            persistence.test_pool(),
            "tenant",
            selected.to_string(),
            UserId::generate().to_string(),
            "",
            String::new(),
            CorrelationId::generate().to_string(),
        )
        .await
        .unwrap();
        let selected_count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM linex.organizations WHERE id = $1::uuid")
                .bind(selected.to_string())
                .fetch_one(&mut *tenant)
                .await
                .unwrap();
        let hidden_count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM linex.organizations WHERE id = $1::uuid")
                .bind(hidden.to_string())
                .fetch_one(&mut *tenant)
                .await
                .unwrap();
        assert_eq!((selected_count, hidden_count), (1, 0));
        let own_update = sqlx::query(
            "UPDATE linex.organizations SET created_at = created_at WHERE id = $1::uuid",
        )
        .bind(selected.to_string())
        .execute(&mut *tenant)
        .await
        .unwrap();
        let cross_update = sqlx::query(
            "UPDATE linex.organizations SET created_at = created_at WHERE id = $1::uuid",
        )
        .bind(hidden.to_string())
        .execute(&mut *tenant)
        .await
        .unwrap();
        assert_eq!(
            (own_update.rows_affected(), cross_update.rows_affected()),
            (1, 0)
        );
        sqlx::query("SELECT pg_catalog.set_config('linex.context_mode', 'platform_global', true)")
            .execute(&mut *tenant)
            .await
            .unwrap();
        let escalated_count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.organizations")
            .fetch_one(&mut *tenant)
            .await
            .unwrap();
        assert_eq!(escalated_count, 0);
        tenant.commit().await.unwrap();
        assert_context_cleared(&persistence).await;
    }

    let mut platform_organization = begin_test_context(
        persistence.test_pool(),
        "platform_organization",
        organization_a.to_string(),
        String::new(),
        "",
        administrator.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let platform_count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.organizations")
        .fetch_one(&mut *platform_organization)
        .await
        .unwrap();
    assert_eq!(platform_count, 1);
    platform_organization.rollback().await.unwrap();
    assert_context_cleared(&persistence).await;

    let temporary_organization = OrganizationId::generate();
    let mut platform_global = begin_test_context(
        persistence.test_pool(),
        "platform_global",
        String::new(),
        String::new(),
        "",
        administrator.to_string(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO linex.organizations (id, created_at) VALUES ($1::uuid, $2::timestamptz)",
    )
    .bind(temporary_organization.to_string())
    .bind("2026-09-04T00:00:00Z")
    .execute(&mut *platform_global)
    .await
    .unwrap();
    let updated = sqlx::query(
        "UPDATE linex.organizations SET created_at = $2::timestamptz WHERE id = $1::uuid",
    )
    .bind(temporary_organization.to_string())
    .bind("2026-09-04T01:00:00Z")
    .execute(&mut *platform_global)
    .await
    .unwrap();
    let deleted = sqlx::query("DELETE FROM linex.organizations WHERE id = $1::uuid")
        .bind(temporary_organization.to_string())
        .execute(&mut *platform_global)
        .await
        .unwrap();
    assert_eq!((updated.rows_affected(), deleted.rows_affected()), (1, 1));
    let normalized_timestamp: bool = sqlx::query_scalar(
        "SELECT created_at = '2026-09-04T00:00:00Z'::timestamptz \
         FROM linex.organizations WHERE id = $1::uuid",
    )
    .bind(organization_a.to_string())
    .fetch_one(&mut *platform_global)
    .await
    .unwrap();
    assert!(normalized_timestamp);
    platform_global.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    let mut system_tenant = begin_test_context(
        persistence.test_pool(),
        "tenant",
        organization_a.to_string(),
        String::new(),
        "manager",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let system_count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.organizations")
        .fetch_one(&mut *system_tenant)
        .await
        .unwrap();
    assert_eq!(system_count, 1);
    system_tenant.commit().await.unwrap();
    assert_context_cleared(&persistence).await;

    let mut malformed = begin_test_context(
        persistence.test_pool(),
        "platform_global",
        organization_b.to_string(),
        String::new(),
        "",
        "not-a-uuid".to_owned(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let malformed_count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.organizations")
        .fetch_one(&mut *malformed)
        .await
        .unwrap();
    assert_eq!(malformed_count, 0);
    malformed.rollback().await.unwrap();

    let mut mixed_tenant = begin_test_context(
        persistence.test_pool(),
        "tenant",
        organization_a.to_string(),
        UserId::generate().to_string(),
        "manager",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    let mixed_count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex.organizations")
        .fetch_one(&mut *mixed_tenant)
        .await
        .unwrap();
    assert_eq!(mixed_count, 0);
    mixed_tenant.rollback().await.unwrap();
    assert_context_cleared(&persistence).await;

    for invalid_id in [
        "550e8400-e29b-11d4-a716-446655440000",
        "550e8400-e29b-41d4-a716-446655440000",
        "550e8400-e29b-81d4-a716-446655440000",
    ] {
        let mut invalid_version = begin_test_context(
            persistence.test_pool(),
            "platform_global",
            String::new(),
            String::new(),
            "",
            administrator.to_string(),
            CorrelationId::generate().to_string(),
        )
        .await
        .unwrap();
        assert!(
            sqlx::query(
                "INSERT INTO linex.organizations (id, created_at) \
                 VALUES ($1::uuid, now())",
            )
            .bind(invalid_id)
            .execute(&mut *invalid_version)
            .await
            .is_err()
        );
        invalid_version.rollback().await.unwrap();
        assert_context_cleared(&persistence).await;
    }

    let timestamp_contract: bool = sqlx::query_scalar(
        "SELECT \
         (SELECT bool_and(attribute.atttypid = 'timestamptz'::regtype) \
          FROM pg_catalog.pg_attribute attribute \
          WHERE attribute.attrelid IN ('linex.users'::regclass, 'linex.organizations'::regclass) \
            AND attribute.attname = 'created_at') \
         AND current_setting('TimeZone') = 'UTC'",
    )
    .fetch_one(persistence.test_pool())
    .await
    .unwrap();
    assert!(timestamp_contract);

    let mut query_error = begin_test_context(
        persistence.test_pool(),
        "tenant",
        organization_a.to_string(),
        UserId::generate().to_string(),
        "",
        String::new(),
        CorrelationId::generate().to_string(),
    )
    .await
    .unwrap();
    assert!(
        sqlx::query("SELECT 1 / 0")
            .execute(&mut *query_error)
            .await
            .is_err()
    );
    query_error.rollback().await.unwrap();
    assert_context_cleared(&persistence).await;

    let cancel_pool = persistence.test_pool().clone();
    let canceled = tokio::spawn(async move {
        let transaction = begin_test_context(
            &cancel_pool,
            "tenant",
            organization_a.to_string(),
            UserId::generate().to_string(),
            "",
            String::new(),
            CorrelationId::generate().to_string(),
        )
        .await
        .unwrap();
        std::future::pending::<()>().await;
        drop(transaction);
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    canceled.abort();
    let _ = canceled.await;
    assert_context_cleared(&persistence).await;
    persistence.close().await;

    // Exact history failures all remain not-ready and are never repaired.
    for mutation in [
        "DELETE FROM linex._sqlx_migrations WHERE version = 3",
        "UPDATE linex._sqlx_migrations SET success = false WHERE version = 3",
        "UPDATE linex._sqlx_migrations SET checksum = decode(repeat('00', 48), 'hex') WHERE version = 1",
        "DELETE FROM linex._sqlx_migrations WHERE version = 1",
        "INSERT INTO linex._sqlx_migrations(version, description, success, checksum, execution_time) VALUES (4, 'synthetic newer', true, decode(repeat('00', 48), 'hex'), 0)",
    ] {
        reset_schema(&migration_url).await;
        migrate(&runtime_url, &migration_url).await;
        let mut connection = migration_connection(&migration_url).await;
        connection.execute(mutation).await.unwrap();
        let error = verify_history(&mut connection).await.unwrap_err();
        assert!(matches!(
            error.kind(),
            PersistenceErrorKind::MigrationFailed | PersistenceErrorKind::SchemaIncompatible
        ));
        drop(connection);
        let not_ready = PostgresPersistence::connect_lazy(
            runtime_options(&runtime_url),
            RuntimePoolConfig::new(1).unwrap(),
        )
        .unwrap();
        assert!(matches!(
            not_ready.readiness().await,
            ReadinessState::NotReady(_)
        ));
        not_ready.close().await;
    }

    // Failed and interrupted migrations leave no partial table/history row.
    let mut connection = migration_connection(&migration_url).await;
    connection
        .execute("DROP SCHEMA IF EXISTS linex_failure CASCADE")
        .await
        .unwrap();
    let failed = custom_migrator(
        "linex_failure",
        "linex_failure._sqlx_migrations",
        "CREATE TABLE linex_failure.partial(value integer); SELECT 1 / 0;",
    );
    assert!(failed.run(&mut connection).await.is_err());
    let partial_exists: bool =
        sqlx::query_scalar("SELECT to_regclass('linex_failure.partial') IS NOT NULL")
            .fetch_one(&mut connection)
            .await
            .unwrap();
    assert!(!partial_exists);

    connection
        .execute("DROP SCHEMA IF EXISTS linex_interrupt CASCADE")
        .await
        .unwrap();
    drop(connection);
    let interrupt_url = migration_url.clone();
    let interrupted = tokio::spawn(async move {
        let mut connection = migration_connection(&interrupt_url).await;
        custom_migrator(
            "linex_interrupt",
            "linex_interrupt._sqlx_migrations",
            "SELECT pg_sleep(1); CREATE TABLE linex_interrupt.partial(value integer);",
        )
        .run_direct(None, &mut connection, false)
        .await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    interrupted.abort();
    let _ = interrupted.await;
    let mut connection = migration_connection(&migration_url).await;
    let recovered = custom_migrator(
        "linex_interrupt",
        "linex_interrupt._sqlx_migrations",
        "CREATE TABLE linex_interrupt.recovered(value integer);",
    );
    tokio::time::timeout(Duration::from_secs(3), recovered.run(&mut connection))
        .await
        .expect("interrupted migration lock must be released")
        .unwrap();

    // Two simultaneous production migrators converge through the real workflow.
    drop(connection);
    reset_schema(&migration_url).await;
    tokio::join!(
        migrate(&runtime_url, &migration_url),
        migrate(&runtime_url, &migration_url),
    );
    let mut connection = migration_connection(&migration_url).await;
    let applied_versions: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM linex._sqlx_migrations ORDER BY version")
            .fetch_all(&mut connection)
            .await
            .unwrap();
    assert_eq!(applied_versions, [1, 2, 3]);

    // A deliberately slow SQLx migration proves advisory-lock serialization.
    connection
        .execute("DROP SCHEMA IF EXISTS linex_concurrent CASCADE")
        .await
        .unwrap();
    drop(connection);
    let first_url = migration_url.clone();
    let second_url = migration_url.clone();
    let first = tokio::spawn(async move {
        let mut connection = migration_connection(&first_url).await;
        custom_migrator(
            "linex_concurrent",
            "linex_concurrent._sqlx_migrations",
            "SELECT pg_sleep(0.5); CREATE TABLE linex_concurrent.created(value integer);",
        )
        .run_direct(None, &mut connection, false)
        .await
    });
    let second = tokio::spawn(async move {
        let mut connection = migration_connection(&second_url).await;
        custom_migrator(
            "linex_concurrent",
            "linex_concurrent._sqlx_migrations",
            "SELECT pg_sleep(0.5); CREATE TABLE linex_concurrent.created(value integer);",
        )
        .run_direct(None, &mut connection, false)
        .await
    });
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();
    let mut connection = migration_connection(&migration_url).await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM linex_concurrent._sqlx_migrations")
        .fetch_one(&mut connection)
        .await
        .unwrap();
    assert_eq!(count, 1);

    // Live TLS chain and hostname checks for both connection constructors.
    for (bad_runtime_name, bad_migration_name) in [
        (
            "LINEX_TEST_DATABASE_RUNTIME_BAD_CA_URL",
            "LINEX_TEST_DATABASE_MIGRATION_BAD_CA_URL",
        ),
        (
            "LINEX_TEST_DATABASE_RUNTIME_BAD_HOST_URL",
            "LINEX_TEST_DATABASE_MIGRATION_BAD_HOST_URL",
        ),
    ] {
        let bad_runtime = required_test_url(bad_runtime_name);
        let bad_migration = required_test_url(bad_migration_name);
        let unavailable = PostgresPersistence::connect_lazy(
            runtime_options(&bad_runtime),
            RuntimePoolConfig::new(1).unwrap(),
        )
        .unwrap();
        assert_eq!(unavailable.readiness().await, ReadinessState::Unavailable);
        unavailable.close().await;
        let error = PostgresMigrator::new(
            migration_options(&bad_migration),
            runtime_options(&bad_runtime),
        )
        .migrate()
        .await
        .unwrap_err();
        assert_eq!(error.kind(), PersistenceErrorKind::Unavailable);
    }

    reset_schema(&migration_url).await;
    migrate(&runtime_url, &migration_url).await;
}
