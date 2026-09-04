CREATE FUNCTION linex.try_uuid_v7(value text)
RETURNS uuid
LANGUAGE plpgsql
IMMUTABLE
STRICT
SECURITY INVOKER
SET search_path = pg_catalog
AS $$
DECLARE
    parsed uuid;
BEGIN
    IF value !~ '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$' THEN
        RETURN NULL;
    END IF;

    BEGIN
        parsed := value::uuid;
    EXCEPTION WHEN invalid_text_representation THEN
        RETURN NULL;
    END;

    IF parsed::text <> value
        OR pg_catalog.uuid_extract_version(parsed) IS DISTINCT FROM 7::smallint
    THEN
        RETURN NULL;
    END IF;

    RETURN parsed;
END;
$$;

CREATE FUNCTION linex.context_organization_id()
RETURNS uuid
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog
RETURN linex.try_uuid_v7(pg_catalog.current_setting('linex.organization_id', true));

CREATE FUNCTION linex.context_is_valid()
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog
RETURN CASE pg_catalog.current_setting('linex.context_mode', true)
    WHEN 'tenant' THEN
        linex.context_organization_id() IS NOT NULL
        AND linex.try_uuid_v7(pg_catalog.current_setting('linex.correlation_id', true)) IS NOT NULL
        AND (
            (
                linex.try_uuid_v7(pg_catalog.current_setting('linex.user_id', true)) IS NOT NULL
                AND pg_catalog.current_setting('linex.system_actor', true) = ''
            )
            OR (
                pg_catalog.current_setting('linex.user_id', true) = ''
                AND pg_catalog.current_setting('linex.system_actor', true) = 'manager'
            )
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

CREATE FUNCTION linex.can_access_organization(organization_id uuid)
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog
RETURN linex.context_is_valid()
    AND (
        pg_catalog.current_setting('linex.context_mode', true) = 'platform_global'
        OR organization_id = linex.context_organization_id()
    );

CREATE POLICY organizations_context_policy
ON linex.organizations
AS PERMISSIVE
FOR ALL
TO linex_runtime
USING (linex.can_access_organization(id))
WITH CHECK (linex.can_access_organization(id));

REVOKE ALL ON FUNCTION linex.try_uuid_v7(text) FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.context_organization_id() FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.context_is_valid() FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.can_access_organization(uuid) FROM PUBLIC;
REVOKE ALL ON TABLE linex._sqlx_migrations FROM PUBLIC;

GRANT USAGE ON SCHEMA linex TO linex_runtime;
GRANT SELECT ON TABLE linex._sqlx_migrations TO linex_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE linex.organizations TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.try_uuid_v7(text) TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.context_organization_id() TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.context_is_valid() TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.can_access_organization(uuid) TO linex_runtime;
