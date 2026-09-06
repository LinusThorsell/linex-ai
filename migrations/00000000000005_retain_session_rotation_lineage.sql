CREATE OR REPLACE FUNCTION linex.purge_expired_sessions(maximum_rows integer)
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
        WHERE absolute_expires_at <= transaction_timestamp()
            OR (
                revocation_reason IS DISTINCT FROM 'rotation'
                AND (
                    revoked_at IS NOT NULL
                    OR inactivity_expires_at <= transaction_timestamp()
                )
            )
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
