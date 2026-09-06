ALTER TABLE linex.sessions
    ADD COLUMN inactivity_timeout_seconds integer,
    ADD COLUMN csrf_token bytea,
    ADD COLUMN revocation_reason text,
    ADD COLUMN replaced_by_session_id uuid;

-- M2.1 was not publicly launched. Invalidate every schema-v3 session rather
-- than creating a nullable/lazy CSRF compatibility path.
UPDATE linex.sessions
SET revoked_at = COALESCE(revoked_at, transaction_timestamp()),
    revocation_reason = 'schema_upgrade',
    inactivity_timeout_seconds = NULL,
    csrf_token = NULL,
    replaced_by_session_id = NULL;

ALTER TABLE linex.sessions
    DROP CONSTRAINT sessions_expiry_order,
    ADD CONSTRAINT sessions_inactivity_timeout_bounded CHECK (
        inactivity_timeout_seconds IS NULL
        OR inactivity_timeout_seconds BETWEEN 1 AND 604800
    ),
    ADD CONSTRAINT sessions_csrf_token_length CHECK (
        csrf_token IS NULL OR octet_length(csrf_token) = 32
    ),
    ADD CONSTRAINT sessions_revocation_reason_known CHECK (
        revocation_reason IS NULL OR revocation_reason IN (
            'current_logout', 'rotation', 'user_wide', 'schema_upgrade'
        )
    ),
    ADD CONSTRAINT sessions_replacement_not_self CHECK (
        replaced_by_session_id IS NULL OR replaced_by_session_id <> id
    ),
    ADD CONSTRAINT sessions_expiry_order CHECK (
        last_seen_at >= created_at
        AND absolute_expires_at > created_at
        AND absolute_expires_at <= created_at + interval '30 days'
        AND inactivity_expires_at > last_seen_at
        AND inactivity_expires_at <= absolute_expires_at
        AND (
            inactivity_timeout_seconds IS NULL
            OR inactivity_expires_at <= last_seen_at
                + make_interval(secs => inactivity_timeout_seconds)
        )
        AND (revoked_at IS NULL OR revoked_at >= created_at)
    ),
    ADD CONSTRAINT sessions_state_consistent CHECK (
        (
            revoked_at IS NULL
            AND revocation_reason IS NULL
            AND replaced_by_session_id IS NULL
            AND inactivity_timeout_seconds IS NOT NULL
            AND csrf_token IS NOT NULL
        )
        OR (
            revoked_at IS NOT NULL
            AND revocation_reason IN ('current_logout', 'user_wide')
            AND replaced_by_session_id IS NULL
            AND inactivity_timeout_seconds IS NOT NULL
            AND csrf_token IS NOT NULL
        )
        OR (
            revoked_at IS NOT NULL
            AND revocation_reason = 'rotation'
            AND inactivity_timeout_seconds IS NOT NULL
            AND csrf_token IS NOT NULL
        )
        OR (
            revoked_at IS NOT NULL
            AND revocation_reason = 'schema_upgrade'
            AND replaced_by_session_id IS NULL
            AND inactivity_timeout_seconds IS NULL
            AND csrf_token IS NULL
        )
    ),
    ADD CONSTRAINT sessions_replaced_by_session_fk
        FOREIGN KEY (replaced_by_session_id)
        REFERENCES linex.sessions(id)
        ON DELETE SET NULL;

DROP INDEX linex.sessions_expiry;

CREATE INDEX sessions_cleanup
ON linex.sessions ((LEAST(inactivity_expires_at, absolute_expires_at)), id);

CREATE INDEX sessions_active_user
ON linex.sessions (user_id, id)
WHERE revoked_at IS NULL;

CREATE INDEX sessions_replacement
ON linex.sessions (replaced_by_session_id)
WHERE replaced_by_session_id IS NOT NULL;

CREATE FUNCTION linex.lock_session_user(target_user_id uuid)
RETURNS boolean
LANGUAGE plpgsql
VOLATILE
SECURITY DEFINER
SET search_path = pg_catalog
AS $$
DECLARE
    user_exists boolean;
BEGIN
    SELECT true
    INTO user_exists
    FROM linex.users
    WHERE id = target_user_id
    FOR UPDATE;

    RETURN COALESCE(user_exists, false);
END;
$$;

REVOKE ALL ON TABLE linex.sessions FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.lock_session_user(uuid) FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON TABLE linex.sessions TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.lock_session_user(uuid) TO linex_runtime;
