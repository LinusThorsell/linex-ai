CREATE TABLE linex.github_identities (
    user_id uuid PRIMARY KEY REFERENCES linex.users(id) ON DELETE CASCADE,
    github_user_id bigint NOT NULL UNIQUE,
    login text NOT NULL,
    display_name text,
    verified_email_status text NOT NULL,
    created_at timestamptz NOT NULL,
    profile_refreshed_at timestamptz NOT NULL,
    email_snapshot_refreshed_at timestamptz NOT NULL,
    CONSTRAINT github_identities_numeric_id_positive CHECK (github_user_id > 0),
    CONSTRAINT github_identities_login_bounded CHECK (
        octet_length(login) BETWEEN 1 AND 255
        AND login !~ '[[:cntrl:]]'
        AND btrim(login) = login
    ),
    CONSTRAINT github_identities_display_name_bounded CHECK (
        display_name IS NULL OR (
            octet_length(display_name) BETWEEN 1 AND 255
            AND display_name !~ '[[:cntrl:]]'
        )
    ),
    CONSTRAINT github_identities_email_status_known CHECK (
        verified_email_status IN ('available', 'missing')
    ),
    CONSTRAINT github_identities_refresh_order CHECK (
        profile_refreshed_at >= created_at
        AND email_snapshot_refreshed_at >= created_at
    )
);

CREATE TABLE linex.github_verified_emails (
    user_id uuid NOT NULL REFERENCES linex.github_identities(user_id) ON DELETE CASCADE,
    original_email text NOT NULL,
    normalized_email text NOT NULL,
    is_primary boolean NOT NULL,
    snapshot_refreshed_at timestamptz NOT NULL,
    PRIMARY KEY (user_id, normalized_email),
    CONSTRAINT github_verified_emails_original_bounded CHECK (
        octet_length(original_email) BETWEEN 3 AND 320
        AND original_email !~ '[[:cntrl:]]'
        AND btrim(original_email) = original_email
    ),
    CONSTRAINT github_verified_emails_normalized_bounded CHECK (
        octet_length(normalized_email) BETWEEN 3 AND 320
        AND normalized_email !~ '[[:cntrl:]]'
        AND btrim(normalized_email) = normalized_email
    )
);

CREATE UNIQUE INDEX github_verified_emails_one_primary
ON linex.github_verified_emails (user_id)
WHERE is_primary;

CREATE TABLE linex.oauth_authorization_attempts (
    id uuid PRIMARY KEY,
    state_hash bytea,
    browser_binding_hash bytea,
    pkce_verifier text,
    status text NOT NULL,
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    claimed_at timestamptz,
    completed_at timestamptz,
    user_id uuid REFERENCES linex.users(id),
    failure_code text,
    CONSTRAINT oauth_attempts_id_uuid_v7 CHECK (
        pg_catalog.uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint
    ),
    CONSTRAINT oauth_attempts_hash_lengths CHECK (
        (state_hash IS NULL OR octet_length(state_hash) = 32)
        AND (browser_binding_hash IS NULL OR octet_length(browser_binding_hash) = 32)
    ),
    CONSTRAINT oauth_attempts_verifier_format CHECK (
        pkce_verifier IS NULL OR (
            octet_length(pkce_verifier) BETWEEN 43 AND 128
            AND pkce_verifier ~ '^[A-Za-z0-9._~-]+$'
        )
    ),
    CONSTRAINT oauth_attempts_status_known CHECK (
        status IN ('pending', 'processing', 'succeeded', 'failed')
    ),
    CONSTRAINT oauth_attempts_expiry_order CHECK (
        expires_at > created_at AND expires_at <= created_at + interval '10 minutes'
    ),
    CONSTRAINT oauth_attempts_failure_known CHECK (
        failure_code IS NULL OR failure_code IN (
            'invalid_flow', 'provider_denied', 'email_verification_required', 'invalid_scope',
            'provider_unavailable', 'rate_limited', 'internal'
        )
    ),
    CONSTRAINT oauth_attempts_state_consistent CHECK (
        (status = 'pending'
            AND state_hash IS NOT NULL
            AND browser_binding_hash IS NOT NULL
            AND pkce_verifier IS NOT NULL
            AND claimed_at IS NULL
            AND completed_at IS NULL
            AND user_id IS NULL
            AND failure_code IS NULL)
        OR (status = 'processing'
            AND state_hash IS NULL
            AND browser_binding_hash IS NULL
            AND pkce_verifier IS NULL
            AND claimed_at IS NOT NULL
            AND completed_at IS NULL
            AND user_id IS NULL
            AND failure_code IS NULL)
        OR (status = 'succeeded'
            AND state_hash IS NULL
            AND browser_binding_hash IS NULL
            AND pkce_verifier IS NULL
            AND claimed_at IS NOT NULL
            AND completed_at IS NOT NULL
            AND user_id IS NOT NULL
            AND failure_code IS NULL)
        OR (status = 'failed'
            AND state_hash IS NULL
            AND browser_binding_hash IS NULL
            AND pkce_verifier IS NULL
            AND claimed_at IS NOT NULL
            AND completed_at IS NOT NULL
            AND user_id IS NULL
            AND failure_code IS NOT NULL)
    )
);

CREATE UNIQUE INDEX oauth_authorization_attempts_state_hash
ON linex.oauth_authorization_attempts (state_hash)
WHERE state_hash IS NOT NULL;

CREATE INDEX oauth_authorization_attempts_expiry
ON linex.oauth_authorization_attempts (expires_at);

CREATE TABLE linex.oauth_completion_results (
    completion_hash bytea PRIMARY KEY,
    outcome text NOT NULL,
    request_id uuid NOT NULL,
    retry_after_seconds integer,
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    consumed_at timestamptz,
    CONSTRAINT oauth_completion_hash_length CHECK (octet_length(completion_hash) = 32),
    CONSTRAINT oauth_completion_outcome_known CHECK (
        outcome IN (
            'authenticated', 'invalid_flow', 'provider_denied',
            'email_verification_required', 'invalid_scope',
            'provider_unavailable', 'rate_limited'
        )
    ),
    CONSTRAINT oauth_completion_retry_consistent CHECK (
        (outcome = 'rate_limited'
            AND retry_after_seconds BETWEEN 1 AND 86400)
        OR (outcome <> 'rate_limited' AND retry_after_seconds IS NULL)
    ),
    CONSTRAINT oauth_completion_request_uuid_v7 CHECK (
        pg_catalog.uuid_extract_version(request_id) IS NOT DISTINCT FROM 7::smallint
    ),
    CONSTRAINT oauth_completion_expiry_order CHECK (
        expires_at > created_at AND expires_at <= created_at + interval '5 minutes'
    ),
    CONSTRAINT oauth_completion_consumed_order CHECK (
        consumed_at IS NULL OR consumed_at >= created_at
    )
);

CREATE INDEX oauth_completion_results_expiry
ON linex.oauth_completion_results (expires_at);

CREATE TABLE linex.sessions (
    id uuid PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES linex.users(id) ON DELETE CASCADE,
    verifier_hash bytea NOT NULL UNIQUE,
    created_at timestamptz NOT NULL,
    last_seen_at timestamptz NOT NULL,
    inactivity_expires_at timestamptz NOT NULL,
    absolute_expires_at timestamptz NOT NULL,
    revoked_at timestamptz,
    CONSTRAINT sessions_id_uuid_v7 CHECK (
        pg_catalog.uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint
    ),
    CONSTRAINT sessions_verifier_hash_length CHECK (octet_length(verifier_hash) = 32),
    CONSTRAINT sessions_expiry_order CHECK (
        last_seen_at >= created_at
        AND inactivity_expires_at > last_seen_at
        AND inactivity_expires_at <= last_seen_at + interval '7 days'
        AND absolute_expires_at > created_at
        AND absolute_expires_at <= created_at + interval '30 days'
        AND inactivity_expires_at <= absolute_expires_at
        AND (revoked_at IS NULL OR revoked_at >= created_at)
    )
);

CREATE INDEX sessions_user_id ON linex.sessions (user_id);
CREATE INDEX sessions_expiry ON linex.sessions (inactivity_expires_at, absolute_expires_at);

CREATE FUNCTION linex.purge_expired_sessions(maximum_rows integer)
RETURNS integer
LANGUAGE plpgsql
VOLATILE
SECURITY DEFINER
SET search_path = pg_catalog
AS $$
DECLARE
    deleted_rows integer;
BEGIN
    IF maximum_rows < 1 OR maximum_rows > 1000 THEN
        RAISE EXCEPTION 'invalid session purge bound' USING ERRCODE = '22023';
    END IF;

    WITH expired AS (
        SELECT id
        FROM linex.sessions
        WHERE revoked_at IS NOT NULL
            OR inactivity_expires_at <= transaction_timestamp()
            OR absolute_expires_at <= transaction_timestamp()
        ORDER BY LEAST(inactivity_expires_at, absolute_expires_at), id
        LIMIT maximum_rows
        FOR UPDATE SKIP LOCKED
    )
    DELETE FROM linex.sessions session
    USING expired
    WHERE session.id = expired.id;

    GET DIAGNOSTICS deleted_rows = ROW_COUNT;
    RETURN deleted_rows;
END;
$$;

CREATE TABLE linex.oauth_rate_limit_buckets (
    client_ip inet NOT NULL,
    kind text NOT NULL,
    window_started_at timestamptz NOT NULL,
    request_count integer NOT NULL,
    expires_at timestamptz NOT NULL,
    PRIMARY KEY (client_ip, kind, window_started_at),
    CONSTRAINT oauth_rate_limit_kind_known CHECK (kind IN ('start', 'callback')),
    CONSTRAINT oauth_rate_limit_count_positive CHECK (request_count > 0),
    CONSTRAINT oauth_rate_limit_expiry_order CHECK (expires_at > window_started_at)
);

CREATE INDEX oauth_rate_limit_buckets_expiry
ON linex.oauth_rate_limit_buckets (expires_at);

REVOKE ALL ON TABLE linex.github_identities FROM PUBLIC;
REVOKE ALL ON TABLE linex.github_verified_emails FROM PUBLIC;
REVOKE ALL ON TABLE linex.oauth_authorization_attempts FROM PUBLIC;
REVOKE ALL ON TABLE linex.oauth_completion_results FROM PUBLIC;
REVOKE ALL ON TABLE linex.sessions FROM PUBLIC;
REVOKE ALL ON TABLE linex.oauth_rate_limit_buckets FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.purge_expired_sessions(integer) FROM PUBLIC;

GRANT SELECT, INSERT ON TABLE linex.users TO linex_runtime;
GRANT SELECT, INSERT, UPDATE ON TABLE linex.github_identities TO linex_runtime;
GRANT SELECT, INSERT, DELETE ON TABLE linex.github_verified_emails TO linex_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE linex.oauth_authorization_attempts TO linex_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE linex.oauth_completion_results TO linex_runtime;
GRANT SELECT, INSERT, UPDATE ON TABLE linex.sessions TO linex_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE linex.oauth_rate_limit_buckets TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.purge_expired_sessions(integer) TO linex_runtime;
