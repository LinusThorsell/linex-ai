DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM linex.organizations) THEN
        RAISE EXCEPTION 'schema 6 requires the unreleased organization scaffold to be empty'
            USING ERRCODE = '55000';
    END IF;
END;
$$;

ALTER TABLE linex.users
    ADD COLUMN lifecycle_state text NOT NULL DEFAULT 'active',
    ADD COLUMN revision bigint NOT NULL DEFAULT 1,
    ADD COLUMN updated_at timestamptz;

UPDATE linex.users SET updated_at = created_at;

ALTER TABLE linex.users
    ALTER COLUMN lifecycle_state DROP DEFAULT,
    ALTER COLUMN revision DROP DEFAULT,
    ALTER COLUMN updated_at SET NOT NULL,
    ADD COLUMN suspended_at timestamptz,
    ADD CONSTRAINT users_lifecycle_state_known CHECK (
        lifecycle_state IN ('active', 'suspended')
    ),
    ADD CONSTRAINT users_revision_positive CHECK (revision >= 1),
    ADD CONSTRAINT users_updated_order CHECK (updated_at >= created_at),
    ADD CONSTRAINT users_suspension_consistent CHECK (
        (lifecycle_state = 'active' AND suspended_at IS NULL)
        OR (lifecycle_state = 'suspended' AND suspended_at IS NOT NULL AND suspended_at >= created_at)
    );

ALTER TABLE linex.oauth_authorization_attempts
    DROP CONSTRAINT oauth_attempts_failure_known,
    ADD CONSTRAINT oauth_attempts_failure_known CHECK (
        failure_code IS NULL OR failure_code IN (
            'invalid_flow', 'provider_denied', 'email_verification_required', 'invalid_scope',
            'provider_unavailable', 'rate_limited', 'account_suspended', 'internal'
        )
    );

ALTER TABLE linex.oauth_completion_results
    DROP CONSTRAINT oauth_completion_outcome_known,
    ADD CONSTRAINT oauth_completion_outcome_known CHECK (
        outcome IN (
            'authenticated', 'invalid_flow', 'provider_denied',
            'email_verification_required', 'invalid_scope',
            'provider_unavailable', 'rate_limited', 'account_suspended'
        )
    );

ALTER TABLE linex.organizations
    ADD COLUMN display_name text NOT NULL,
    ADD COLUMN lifecycle_state text NOT NULL,
    ADD COLUMN revision bigint NOT NULL,
    ADD COLUMN updated_at timestamptz NOT NULL,
    ADD COLUMN created_by_user_id uuid NOT NULL REFERENCES linex.users(id),
    ADD COLUMN suspended_at timestamptz,
    ADD CONSTRAINT organizations_name_bounded CHECK (
        octet_length(display_name) BETWEEN 1 AND 120
        AND display_name !~ '[[:cntrl:]]'
        AND btrim(display_name) = display_name
    ),
    ADD CONSTRAINT organizations_lifecycle_state_known CHECK (
        lifecycle_state IN ('active', 'suspended')
    ),
    ADD CONSTRAINT organizations_revision_positive CHECK (revision >= 1),
    ADD CONSTRAINT organizations_updated_order CHECK (updated_at >= created_at),
    ADD CONSTRAINT organizations_suspension_consistent CHECK (
        (lifecycle_state = 'active' AND suspended_at IS NULL)
        OR (lifecycle_state = 'suspended' AND suspended_at IS NOT NULL AND suspended_at >= created_at)
    );

CREATE INDEX organizations_created_by_user
ON linex.organizations (created_by_user_id);

CREATE INDEX organizations_page
ON linex.organizations (created_at, id);

CREATE TABLE linex.organization_memberships (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL REFERENCES linex.organizations(id),
    user_id uuid NOT NULL REFERENCES linex.users(id),
    role text NOT NULL,
    revision bigint NOT NULL,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    CONSTRAINT organization_memberships_id_uuid_v7 CHECK (
        pg_catalog.uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint
    ),
    CONSTRAINT organization_memberships_role_known CHECK (role IN ('owner', 'member')),
    CONSTRAINT organization_memberships_revision_positive CHECK (revision >= 1),
    CONSTRAINT organization_memberships_updated_order CHECK (updated_at >= created_at),
    CONSTRAINT organization_memberships_user_unique UNIQUE (organization_id, user_id),
    CONSTRAINT organization_memberships_id_organization_unique UNIQUE (id, organization_id)
);

CREATE INDEX organization_memberships_user_page
ON linex.organization_memberships (user_id, created_at, id);

CREATE INDEX organization_memberships_organization_page
ON linex.organization_memberships (organization_id, created_at, id);

CREATE INDEX organization_memberships_owners
ON linex.organization_memberships (organization_id, id)
WHERE role = 'owner';

CREATE TABLE linex.audit_events (
    id uuid PRIMARY KEY,
    actor_type text NOT NULL,
    actor_user_id uuid NOT NULL REFERENCES linex.users(id),
    effective_scope text NOT NULL,
    organization_id uuid REFERENCES linex.organizations(id),
    action text NOT NULL,
    target_type text NOT NULL,
    target_id uuid,
    before_state jsonb,
    after_state jsonb,
    reason text,
    correlation_id uuid NOT NULL,
    occurred_at timestamptz NOT NULL,
    CONSTRAINT audit_events_id_uuid_v7 CHECK (
        pg_catalog.uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint
    ),
    CONSTRAINT audit_events_actor_known CHECK (actor_type = 'authenticated_user'),
    CONSTRAINT audit_events_scope_known CHECK (
        effective_scope IN ('platform_global', 'platform_organization', 'organization')
    ),
    CONSTRAINT audit_events_scope_consistent CHECK (
        (effective_scope = 'platform_global' AND organization_id IS NULL)
        OR (effective_scope IN ('platform_organization', 'organization') AND organization_id IS NOT NULL)
    ),
    CONSTRAINT audit_events_action_bounded CHECK (
        octet_length(action) BETWEEN 1 AND 100 AND action ~ '^[a-z_]+(\.[a-z_]+)+$'
    ),
    CONSTRAINT audit_events_target_known CHECK (
        target_type IN (
            'configuration_collection', 'organization_collection', 'membership_collection',
            'organization', 'membership', 'user'
        )
    ),
    CONSTRAINT audit_events_target_consistent CHECK (
        (target_type IN ('configuration_collection', 'organization_collection', 'membership_collection') AND target_id IS NULL)
        OR (target_type IN ('organization', 'membership', 'user') AND target_id IS NOT NULL)
    ),
    CONSTRAINT audit_events_before_object CHECK (
        before_state IS NULL OR (
            jsonb_typeof(before_state) = 'object'
            AND octet_length(before_state::text) <= 4096
        )
    ),
    CONSTRAINT audit_events_after_object CHECK (
        after_state IS NULL OR (
            jsonb_typeof(after_state) = 'object'
            AND octet_length(after_state::text) <= 4096
        )
    ),
    CONSTRAINT audit_events_reason_bounded CHECK (
        reason IS NULL OR (
            octet_length(reason) BETWEEN 1 AND 500
            AND reason !~ '[[:cntrl:]]'
            AND btrim(reason) = reason
        )
    ),
    CONSTRAINT audit_events_correlation_uuid_v7 CHECK (
        pg_catalog.uuid_extract_version(correlation_id) IS NOT DISTINCT FROM 7::smallint
    )
);

CREATE INDEX audit_events_organization_time
ON linex.audit_events (organization_id, occurred_at, id)
WHERE organization_id IS NOT NULL;

CREATE INDEX audit_events_actor_time
ON linex.audit_events (actor_user_id, occurred_at, id);

CREATE TABLE linex.platform_idempotency_records (
    id uuid PRIMARY KEY,
    actor_user_id uuid NOT NULL REFERENCES linex.users(id),
    operation text NOT NULL,
    key_hash bytea NOT NULL,
    request_fingerprint bytea NOT NULL,
    response_status smallint NOT NULL,
    response_body jsonb NOT NULL,
    response_etag text,
    response_location text,
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    CONSTRAINT platform_idempotency_id_uuid_v7 CHECK (
        pg_catalog.uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint
    ),
    CONSTRAINT platform_idempotency_operation_bounded CHECK (
        octet_length(operation) BETWEEN 1 AND 80 AND operation ~ '^[a-z_]+(\.[a-z_]+)+$'
    ),
    CONSTRAINT platform_idempotency_hash_lengths CHECK (
        octet_length(key_hash) = 32 AND octet_length(request_fingerprint) = 32
    ),
    CONSTRAINT platform_idempotency_response_bounded CHECK (
        response_status BETWEEN 200 AND 299
        AND jsonb_typeof(response_body) = 'object'
        AND octet_length(response_body::text) <= 16384
        AND (response_etag IS NULL OR octet_length(response_etag) <= 64)
        AND (response_location IS NULL OR octet_length(response_location) <= 512)
    ),
    CONSTRAINT platform_idempotency_expiry CHECK (
        expires_at > created_at AND expires_at <= created_at + interval '24 hours'
    ),
    CONSTRAINT platform_idempotency_scope_unique UNIQUE (actor_user_id, operation, key_hash)
);

CREATE INDEX platform_idempotency_expiry
ON linex.platform_idempotency_records (expires_at, id);

CREATE TABLE linex.organization_idempotency_records (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL REFERENCES linex.organizations(id),
    actor_user_id uuid NOT NULL REFERENCES linex.users(id),
    operation text NOT NULL,
    key_hash bytea NOT NULL,
    request_fingerprint bytea NOT NULL,
    response_status smallint NOT NULL,
    response_body jsonb NOT NULL,
    response_etag text,
    response_location text,
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL,
    CONSTRAINT organization_idempotency_id_uuid_v7 CHECK (
        pg_catalog.uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint
    ),
    CONSTRAINT organization_idempotency_operation_bounded CHECK (
        octet_length(operation) BETWEEN 1 AND 80 AND operation ~ '^[a-z_]+(\.[a-z_]+)+$'
    ),
    CONSTRAINT organization_idempotency_hash_lengths CHECK (
        octet_length(key_hash) = 32 AND octet_length(request_fingerprint) = 32
    ),
    CONSTRAINT organization_idempotency_response_bounded CHECK (
        response_status BETWEEN 200 AND 299
        AND jsonb_typeof(response_body) = 'object'
        AND octet_length(response_body::text) <= 16384
        AND (response_etag IS NULL OR octet_length(response_etag) <= 64)
        AND (response_location IS NULL OR octet_length(response_location) <= 512)
    ),
    CONSTRAINT organization_idempotency_expiry CHECK (
        expires_at > created_at AND expires_at <= created_at + interval '24 hours'
    ),
    CONSTRAINT organization_idempotency_scope_unique UNIQUE (
        organization_id, actor_user_id, operation, key_hash
    )
);

CREATE INDEX organization_idempotency_expiry
ON linex.organization_idempotency_records (expires_at, id);

CREATE OR REPLACE FUNCTION linex.context_user_id()
RETURNS uuid
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog
RETURN linex.try_uuid_v7(pg_catalog.current_setting('linex.user_id', true));

CREATE OR REPLACE FUNCTION linex.context_is_valid()
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog
RETURN CASE pg_catalog.current_setting('linex.context_mode', true)
    WHEN 'user_self' THEN
        linex.context_user_id() IS NOT NULL
        AND linex.try_uuid_v7(pg_catalog.current_setting('linex.correlation_id', true)) IS NOT NULL
        AND pg_catalog.current_setting('linex.organization_id', true) = ''
        AND pg_catalog.current_setting('linex.system_actor', true) = ''
        AND pg_catalog.current_setting('linex.platform_admin_id', true) = ''
    WHEN 'tenant' THEN
        linex.context_organization_id() IS NOT NULL
        AND linex.try_uuid_v7(pg_catalog.current_setting('linex.correlation_id', true)) IS NOT NULL
        AND (
            (linex.context_user_id() IS NOT NULL AND pg_catalog.current_setting('linex.system_actor', true) = '')
            OR (pg_catalog.current_setting('linex.user_id', true) = '' AND pg_catalog.current_setting('linex.system_actor', true) = 'manager')
        )
        AND pg_catalog.current_setting('linex.platform_admin_id', true) = ''
    WHEN 'platform_organization' THEN
        linex.context_organization_id() IS NOT NULL
        AND linex.try_uuid_v7(pg_catalog.current_setting('linex.platform_admin_id', true)) IS NOT NULL
        AND linex.try_uuid_v7(pg_catalog.current_setting('linex.correlation_id', true)) IS NOT NULL
        AND pg_catalog.current_setting('linex.user_id', true) = ''
        AND pg_catalog.current_setting('linex.system_actor', true) = ''
    WHEN 'platform_global' THEN
        pg_catalog.current_setting('linex.organization_id', true) = ''
        AND linex.try_uuid_v7(pg_catalog.current_setting('linex.platform_admin_id', true)) IS NOT NULL
        AND linex.try_uuid_v7(pg_catalog.current_setting('linex.correlation_id', true)) IS NOT NULL
        AND pg_catalog.current_setting('linex.user_id', true) = ''
        AND pg_catalog.current_setting('linex.system_actor', true) = ''
    ELSE false
END;

CREATE FUNCTION linex.current_user_is_member(target_organization_id uuid)
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY DEFINER
SET search_path = pg_catalog
RETURN EXISTS (
    SELECT 1
    FROM linex.organization_memberships membership
    WHERE membership.organization_id = target_organization_id
      AND membership.user_id = linex.context_user_id()
);

CREATE OR REPLACE FUNCTION linex.can_access_organization(organization_id uuid)
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog
RETURN linex.context_is_valid() AND CASE pg_catalog.current_setting('linex.context_mode', true)
    WHEN 'user_self' THEN linex.current_user_is_member($1)
    WHEN 'tenant' THEN
        $1 = linex.context_organization_id()
        AND (
            pg_catalog.current_setting('linex.system_actor', true) = 'manager'
            OR linex.current_user_is_member($1)
        )
    WHEN 'platform_organization' THEN $1 = linex.context_organization_id()
    WHEN 'platform_global' THEN true
    ELSE false
END;

DROP POLICY organizations_context_policy ON linex.organizations;

CREATE POLICY organizations_context_policy
ON linex.organizations
AS PERMISSIVE
FOR ALL
TO linex_runtime
USING (
    linex.context_is_valid()
    AND CASE pg_catalog.current_setting('linex.context_mode', true)
        WHEN 'user_self' THEN linex.current_user_is_member(id)
        WHEN 'tenant' THEN
            id = linex.context_organization_id()
            AND lifecycle_state = 'active'
            AND (
                pg_catalog.current_setting('linex.system_actor', true) = 'manager'
                OR linex.current_user_is_member(id)
            )
        WHEN 'platform_organization' THEN id = linex.context_organization_id()
        WHEN 'platform_global' THEN true
        ELSE false
    END
)
WITH CHECK (
    linex.context_is_valid()
    AND CASE pg_catalog.current_setting('linex.context_mode', true)
        WHEN 'tenant' THEN
            id = linex.context_organization_id()
            AND lifecycle_state = 'active'
            AND (
                pg_catalog.current_setting('linex.system_actor', true) = 'manager'
                OR linex.current_user_is_member(id)
            )
        WHEN 'platform_organization' THEN id = linex.context_organization_id()
        WHEN 'platform_global' THEN true
        ELSE false
    END
);

ALTER TABLE linex.organization_memberships ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.organization_memberships FORCE ROW LEVEL SECURITY;

CREATE POLICY organization_memberships_context_policy
ON linex.organization_memberships
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    linex.context_is_valid()
    AND CASE pg_catalog.current_setting('linex.context_mode', true)
        WHEN 'user_self' THEN user_id = linex.context_user_id()
        WHEN 'tenant' THEN organization_id = linex.context_organization_id()
        WHEN 'platform_organization' THEN organization_id = linex.context_organization_id()
        WHEN 'platform_global' THEN true
        ELSE false
    END
)
WITH CHECK (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) <> 'user_self'
    AND CASE pg_catalog.current_setting('linex.context_mode', true)
        WHEN 'tenant' THEN organization_id = linex.context_organization_id()
        WHEN 'platform_organization' THEN organization_id = linex.context_organization_id()
        WHEN 'platform_global' THEN true
        ELSE false
    END
);

ALTER TABLE linex.audit_events ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.audit_events FORCE ROW LEVEL SECURITY;

CREATE POLICY audit_events_insert_policy
ON linex.audit_events
AS PERMISSIVE
FOR INSERT
TO linex_runtime
WITH CHECK (
    linex.context_is_valid()
    AND actor_user_id = COALESCE(linex.context_user_id(), linex.try_uuid_v7(pg_catalog.current_setting('linex.platform_admin_id', true)))
    AND CASE effective_scope
        WHEN 'platform_global' THEN pg_catalog.current_setting('linex.context_mode', true) = 'platform_global' AND organization_id IS NULL
        WHEN 'platform_organization' THEN pg_catalog.current_setting('linex.context_mode', true) = 'platform_organization' AND organization_id = linex.context_organization_id()
        WHEN 'organization' THEN pg_catalog.current_setting('linex.context_mode', true) = 'tenant' AND organization_id = linex.context_organization_id()
        ELSE false
    END
);

ALTER TABLE linex.platform_idempotency_records ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.platform_idempotency_records FORCE ROW LEVEL SECURITY;

CREATE POLICY platform_idempotency_context_policy
ON linex.platform_idempotency_records
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'platform_global'
    AND actor_user_id = linex.try_uuid_v7(pg_catalog.current_setting('linex.platform_admin_id', true))
)
WITH CHECK (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'platform_global'
    AND actor_user_id = linex.try_uuid_v7(pg_catalog.current_setting('linex.platform_admin_id', true))
);

ALTER TABLE linex.organization_idempotency_records ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.organization_idempotency_records FORCE ROW LEVEL SECURITY;

CREATE POLICY organization_idempotency_context_policy
ON linex.organization_idempotency_records
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    linex.context_is_valid()
    AND actor_user_id = COALESCE(linex.context_user_id(), linex.try_uuid_v7(pg_catalog.current_setting('linex.platform_admin_id', true)))
    AND linex.can_access_organization(organization_id)
)
WITH CHECK (
    linex.context_is_valid()
    AND actor_user_id = COALESCE(linex.context_user_id(), linex.try_uuid_v7(pg_catalog.current_setting('linex.platform_admin_id', true)))
    AND linex.can_access_organization(organization_id)
);

CREATE FUNCTION linex.purge_expired_platform_idempotency(maximum_rows integer)
RETURNS integer
LANGUAGE plpgsql
VOLATILE
SECURITY DEFINER
SET search_path = pg_catalog
AS $$
DECLARE deleted_rows integer;
BEGIN
    IF maximum_rows < 1 OR maximum_rows > 1000 THEN
        RAISE EXCEPTION 'invalid idempotency purge bound' USING ERRCODE = '22023';
    END IF;
    WITH expired AS (
        SELECT id FROM linex.platform_idempotency_records
        WHERE expires_at <= transaction_timestamp()
        ORDER BY expires_at, id LIMIT maximum_rows FOR UPDATE SKIP LOCKED
    )
    DELETE FROM linex.platform_idempotency_records record USING expired
    WHERE record.id = expired.id;
    GET DIAGNOSTICS deleted_rows = ROW_COUNT;
    RETURN deleted_rows;
END;
$$;

CREATE FUNCTION linex.purge_expired_organization_idempotency(maximum_rows integer)
RETURNS integer
LANGUAGE plpgsql
VOLATILE
SECURITY DEFINER
SET search_path = pg_catalog
AS $$
DECLARE deleted_rows integer;
BEGIN
    IF maximum_rows < 1 OR maximum_rows > 1000 THEN
        RAISE EXCEPTION 'invalid idempotency purge bound' USING ERRCODE = '22023';
    END IF;
    WITH expired AS (
        SELECT id FROM linex.organization_idempotency_records
        WHERE expires_at <= transaction_timestamp()
        ORDER BY expires_at, id LIMIT maximum_rows FOR UPDATE SKIP LOCKED
    )
    DELETE FROM linex.organization_idempotency_records record USING expired
    WHERE record.id = expired.id;
    GET DIAGNOSTICS deleted_rows = ROW_COUNT;
    RETURN deleted_rows;
END;
$$;

CREATE FUNCTION linex.delete_expired_platform_idempotency(
    scoped_actor_user_id uuid,
    scoped_key_hash bytea
)
RETURNS integer
LANGUAGE plpgsql
VOLATILE
SECURITY DEFINER
SET search_path = pg_catalog
AS $$
DECLARE deleted_rows integer;
BEGIN
    IF NOT linex.context_is_valid()
        OR pg_catalog.current_setting('linex.context_mode', true) <> 'platform_global'
        OR scoped_actor_user_id IS DISTINCT FROM linex.try_uuid_v7(
            pg_catalog.current_setting('linex.platform_admin_id', true)
        )
        OR pg_catalog.octet_length(scoped_key_hash) <> 32
    THEN
        RAISE EXCEPTION 'invalid scoped idempotency deletion' USING ERRCODE = '42501';
    END IF;

    DELETE FROM linex.platform_idempotency_records
    WHERE actor_user_id = scoped_actor_user_id
        AND operation = 'organization.create'
        AND key_hash = scoped_key_hash
        AND expires_at <= pg_catalog.transaction_timestamp();
    GET DIAGNOSTICS deleted_rows = ROW_COUNT;
    RETURN deleted_rows;
END;
$$;

CREATE FUNCTION linex.delete_expired_organization_idempotency(
    scoped_organization_id uuid,
    scoped_actor_user_id uuid,
    scoped_key_hash bytea
)
RETURNS integer
LANGUAGE plpgsql
VOLATILE
SECURITY DEFINER
SET search_path = pg_catalog
AS $$
DECLARE deleted_rows integer;
BEGIN
    IF NOT linex.context_is_valid()
        OR pg_catalog.current_setting('linex.context_mode', true) NOT IN (
            'tenant',
            'platform_organization'
        )
        OR scoped_organization_id IS DISTINCT FROM linex.context_organization_id()
        OR NOT linex.can_access_organization(scoped_organization_id)
        OR scoped_actor_user_id IS DISTINCT FROM COALESCE(
            linex.context_user_id(),
            linex.try_uuid_v7(pg_catalog.current_setting('linex.platform_admin_id', true))
        )
        OR pg_catalog.octet_length(scoped_key_hash) <> 32
    THEN
        RAISE EXCEPTION 'invalid scoped idempotency deletion' USING ERRCODE = '42501';
    END IF;

    DELETE FROM linex.organization_idempotency_records
    WHERE organization_id = scoped_organization_id
        AND actor_user_id = scoped_actor_user_id
        AND operation = 'membership.add'
        AND key_hash = scoped_key_hash
        AND expires_at <= pg_catalog.transaction_timestamp();
    GET DIAGNOSTICS deleted_rows = ROW_COUNT;
    RETURN deleted_rows;
END;
$$;

REVOKE ALL ON TABLE linex.organization_memberships FROM PUBLIC;
REVOKE ALL ON TABLE linex.audit_events FROM PUBLIC;
REVOKE ALL ON TABLE linex.platform_idempotency_records FROM PUBLIC;
REVOKE ALL ON TABLE linex.organization_idempotency_records FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.context_user_id() FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.current_user_is_member(uuid) FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.purge_expired_platform_idempotency(integer) FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.purge_expired_organization_idempotency(integer) FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.delete_expired_platform_idempotency(uuid, bytea) FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.delete_expired_organization_idempotency(uuid, uuid, bytea) FROM PUBLIC;

GRANT UPDATE (lifecycle_state, revision, updated_at, suspended_at)
ON TABLE linex.users TO linex_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE
ON TABLE linex.organization_memberships TO linex_runtime;
GRANT INSERT ON TABLE linex.audit_events TO linex_runtime;
GRANT SELECT, INSERT ON TABLE linex.platform_idempotency_records TO linex_runtime;
GRANT SELECT, INSERT ON TABLE linex.organization_idempotency_records TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.context_user_id() TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.current_user_is_member(uuid) TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.purge_expired_platform_idempotency(integer) TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.purge_expired_organization_idempotency(integer) TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.delete_expired_platform_idempotency(uuid, bytea) TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.delete_expired_organization_idempotency(uuid, uuid, bytea) TO linex_runtime;
