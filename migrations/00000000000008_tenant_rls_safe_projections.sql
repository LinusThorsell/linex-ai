CREATE FUNCTION linex.context_bootstrap_operation()
RETURNS text
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog
RETURN pg_catalog.current_setting('linex.bootstrap_operation', true);

CREATE OR REPLACE FUNCTION linex.context_is_valid()
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog
RETURN CASE pg_catalog.current_setting('linex.context_mode', true)
    WHEN 'identity_bootstrap' THEN
        linex.context_bootstrap_operation() IN (
            'oauth_protocol', 'identity_refresh', 'session_protocol', 'rate_limit'
        )
        AND pg_catalog.current_setting('linex.organization_id', true) = ''
        AND pg_catalog.current_setting('linex.user_id', true) = ''
        AND pg_catalog.current_setting('linex.system_actor', true) = ''
        AND pg_catalog.current_setting('linex.platform_admin_id', true) = ''
        AND pg_catalog.current_setting('linex.eligible_email', true) = ''
        AND linex.try_uuid_v7(
            pg_catalog.current_setting('linex.correlation_id', true)
        ) IS NOT NULL
    WHEN 'user_self' THEN
        linex.context_user_id() IS NOT NULL
        AND linex.try_uuid_v7(pg_catalog.current_setting('linex.correlation_id', true)) IS NOT NULL
        AND pg_catalog.current_setting('linex.organization_id', true) = ''
        AND pg_catalog.current_setting('linex.system_actor', true) = ''
        AND pg_catalog.current_setting('linex.platform_admin_id', true) = ''
        AND pg_catalog.current_setting('linex.bootstrap_operation', true) = ''
        AND pg_catalog.current_setting('linex.eligible_email', true) = ''
    WHEN 'tenant' THEN
        linex.context_organization_id() IS NOT NULL
        AND linex.try_uuid_v7(pg_catalog.current_setting('linex.correlation_id', true)) IS NOT NULL
        AND (
            (
                linex.context_user_id() IS NOT NULL
                AND pg_catalog.current_setting('linex.system_actor', true) = ''
            )
            OR (
                pg_catalog.current_setting('linex.user_id', true) = ''
                AND pg_catalog.current_setting('linex.system_actor', true) = 'manager'
            )
        )
        AND pg_catalog.current_setting('linex.platform_admin_id', true) = ''
        AND pg_catalog.current_setting('linex.bootstrap_operation', true) = ''
        AND (
            pg_catalog.current_setting('linex.eligible_email', true) = ''
            OR (
                pg_catalog.octet_length(
                    pg_catalog.current_setting('linex.eligible_email', true)
                ) BETWEEN 3 AND 320
                AND pg_catalog.current_setting('linex.eligible_email', true)
                    = pg_catalog.btrim(
                        pg_catalog.current_setting('linex.eligible_email', true)
                    )
                AND pg_catalog.current_setting('linex.eligible_email', true)
                    !~ '[[:cntrl:]]'
            )
        )
    WHEN 'platform_organization' THEN
        linex.context_organization_id() IS NOT NULL
        AND linex.try_uuid_v7(pg_catalog.current_setting('linex.platform_admin_id', true)) IS NOT NULL
        AND linex.try_uuid_v7(pg_catalog.current_setting('linex.correlation_id', true)) IS NOT NULL
        AND pg_catalog.current_setting('linex.user_id', true) = ''
        AND pg_catalog.current_setting('linex.system_actor', true) = ''
        AND pg_catalog.current_setting('linex.bootstrap_operation', true) = ''
        AND (
            pg_catalog.current_setting('linex.eligible_email', true) = ''
            OR (
                pg_catalog.octet_length(
                    pg_catalog.current_setting('linex.eligible_email', true)
                ) BETWEEN 3 AND 320
                AND pg_catalog.current_setting('linex.eligible_email', true)
                    = pg_catalog.btrim(
                        pg_catalog.current_setting('linex.eligible_email', true)
                    )
                AND pg_catalog.current_setting('linex.eligible_email', true)
                    !~ '[[:cntrl:]]'
            )
        )
    WHEN 'platform_global' THEN
        pg_catalog.current_setting('linex.organization_id', true) = ''
        AND linex.try_uuid_v7(pg_catalog.current_setting('linex.platform_admin_id', true)) IS NOT NULL
        AND linex.try_uuid_v7(pg_catalog.current_setting('linex.correlation_id', true)) IS NOT NULL
        AND pg_catalog.current_setting('linex.user_id', true) = ''
        AND pg_catalog.current_setting('linex.system_actor', true) = ''
        AND pg_catalog.current_setting('linex.bootstrap_operation', true) = ''
        AND (
            pg_catalog.current_setting('linex.eligible_email', true) = ''
            OR (
                pg_catalog.octet_length(
                    pg_catalog.current_setting('linex.eligible_email', true)
                ) BETWEEN 3 AND 320
                AND pg_catalog.current_setting('linex.eligible_email', true)
                    = pg_catalog.btrim(
                        pg_catalog.current_setting('linex.eligible_email', true)
                    )
                AND pg_catalog.current_setting('linex.eligible_email', true)
                    !~ '[[:cntrl:]]'
            )
        )
    ELSE false
END;

CREATE OR REPLACE FUNCTION linex.current_user_is_member(target_organization_id uuid)
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog
RETURN EXISTS (
    SELECT 1
    FROM linex.organization_memberships membership
    WHERE membership.organization_id = target_organization_id
      AND membership.user_id = linex.context_user_id()
);

CREATE FUNCTION linex.current_user_is_owner(target_organization_id uuid)
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog
RETURN EXISTS (
    SELECT 1
    FROM linex.organization_memberships membership
    WHERE membership.organization_id = target_organization_id
      AND membership.user_id = linex.context_user_id()
      AND membership.role = 'owner'
);

CREATE FUNCTION linex.current_user_has_project_access(
    target_organization_id uuid,
    target_project_id uuid
)
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog
RETURN EXISTS (
    SELECT 1
    FROM linex.organization_memberships membership
    LEFT JOIN linex.project_role_assignments assignment
      ON assignment.organization_id = membership.organization_id
     AND assignment.organization_membership_id = membership.id
     AND assignment.project_id = target_project_id
    WHERE membership.organization_id = target_organization_id
      AND membership.user_id = linex.context_user_id()
      AND (membership.role = 'owner' OR assignment.id IS NOT NULL)
);

CREATE FUNCTION linex.context_user_is_active()
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY DEFINER
SET search_path = pg_catalog
RETURN EXISTS (
    SELECT 1
    FROM linex.users account
    WHERE account.id = linex.context_user_id()
      AND account.lifecycle_state = 'active'
);

CREATE FUNCTION linex.context_can_access_user(target_user_id uuid)
RETURNS boolean
LANGUAGE sql
STABLE
SECURITY INVOKER
SET search_path = pg_catalog
RETURN linex.context_is_valid() AND CASE
    WHEN pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
        THEN linex.context_bootstrap_operation() IN (
            'oauth_protocol', 'identity_refresh', 'session_protocol'
        )
    WHEN pg_catalog.current_setting('linex.context_mode', true) = 'user_self'
        THEN target_user_id = linex.context_user_id()
    WHEN pg_catalog.current_setting('linex.context_mode', true) = 'tenant'
        THEN pg_catalog.current_setting('linex.system_actor', true) = ''
        AND linex.current_user_is_member(linex.context_organization_id())
        AND (
            EXISTS (
                SELECT 1 FROM linex.organization_memberships target_membership
                WHERE target_membership.organization_id = linex.context_organization_id()
                  AND target_membership.user_id = target_user_id
            )
            OR EXISTS (
                SELECT 1 FROM linex.github_verified_emails eligible
                WHERE eligible.user_id = target_user_id
                  AND eligible.normalized_email = pg_catalog.current_setting(
                      'linex.eligible_email', true
                  )
                  AND pg_catalog.current_setting('linex.eligible_email', true) <> ''
            )
        )
    WHEN pg_catalog.current_setting('linex.context_mode', true) = 'platform_organization'
        THEN target_user_id = linex.try_uuid_v7(
            pg_catalog.current_setting('linex.platform_admin_id', true)
        )
        OR EXISTS (
            SELECT 1 FROM linex.organization_memberships target_membership
            WHERE target_membership.organization_id = linex.context_organization_id()
              AND target_membership.user_id = target_user_id
        )
        OR EXISTS (
            SELECT 1 FROM linex.github_verified_emails eligible
            WHERE eligible.user_id = target_user_id
              AND eligible.normalized_email = pg_catalog.current_setting(
                  'linex.eligible_email', true
              )
              AND pg_catalog.current_setting('linex.eligible_email', true) <> ''
        )
    WHEN pg_catalog.current_setting('linex.context_mode', true) = 'platform_global'
        THEN true
    ELSE false
END;

ALTER TABLE linex.users ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.users FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_identities ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_identities FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_verified_emails ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_verified_emails FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.oauth_authorization_attempts ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.oauth_authorization_attempts FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.oauth_completion_results ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.oauth_completion_results FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.sessions ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.sessions FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.oauth_rate_limit_buckets ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.oauth_rate_limit_buckets FORCE ROW LEVEL SECURITY;

CREATE POLICY users_select_policy
ON linex.users
AS PERMISSIVE
FOR SELECT
TO linex_runtime
USING (
    linex.context_can_access_user(id)
    AND CASE pg_catalog.current_setting('linex.context_mode', true)
        WHEN 'user_self' THEN lifecycle_state = 'active'
        ELSE true
    END
);

CREATE POLICY users_identity_insert_policy
ON linex.users
AS PERMISSIVE
FOR INSERT
TO linex_runtime
WITH CHECK (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
    AND linex.context_bootstrap_operation() = 'identity_refresh'
);

CREATE POLICY users_platform_update_policy
ON linex.users
AS PERMISSIVE
FOR UPDATE
TO linex_runtime
USING (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'platform_global'
)
WITH CHECK (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'platform_global'
);

CREATE POLICY users_owner_maintenance_policy
ON linex.users
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    current_user = pg_catalog.pg_get_userbyid(
        (SELECT relation.relowner FROM pg_catalog.pg_class relation
         WHERE relation.oid = 'linex.users'::regclass)
    )
)
WITH CHECK (
    current_user = pg_catalog.pg_get_userbyid(
        (SELECT relation.relowner FROM pg_catalog.pg_class relation
         WHERE relation.oid = 'linex.users'::regclass)
    )
);

CREATE POLICY github_identities_select_policy
ON linex.github_identities
AS PERMISSIVE
FOR SELECT
TO PUBLIC
USING (
    linex.context_can_access_user(user_id)
    AND (
        pg_catalog.current_setting('linex.context_mode', true) <> 'user_self'
        OR linex.context_user_is_active()
    )
);

CREATE POLICY github_identities_insert_policy
ON linex.github_identities
AS PERMISSIVE
FOR INSERT
TO PUBLIC
WITH CHECK (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
    AND linex.context_bootstrap_operation() = 'identity_refresh'
);

CREATE POLICY github_identities_update_policy
ON linex.github_identities
AS PERMISSIVE
FOR UPDATE
TO PUBLIC
USING (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
    AND linex.context_bootstrap_operation() = 'identity_refresh'
)
WITH CHECK (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
    AND linex.context_bootstrap_operation() = 'identity_refresh'
);

CREATE POLICY github_identities_owner_maintenance_policy
ON linex.github_identities
AS PERMISSIVE
FOR SELECT
TO PUBLIC
USING (
    current_user = pg_catalog.pg_get_userbyid(
        (SELECT relation.relowner FROM pg_catalog.pg_class relation
         WHERE relation.oid = 'linex.github_identities'::regclass)
    )
);

CREATE POLICY github_verified_emails_select_policy
ON linex.github_verified_emails
AS PERMISSIVE
FOR SELECT
TO PUBLIC
USING (
    linex.context_is_valid()
    AND (
        (
            pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
            AND linex.context_bootstrap_operation() = 'identity_refresh'
        )
        OR (
            pg_catalog.current_setting('linex.context_mode', true) = 'user_self'
            AND user_id = linex.context_user_id()
            AND linex.context_user_is_active()
        )
        OR (
            pg_catalog.current_setting('linex.context_mode', true) IN (
                'tenant', 'platform_organization', 'platform_global'
            )
            AND normalized_email = pg_catalog.current_setting(
                'linex.eligible_email', true
            )
            AND pg_catalog.current_setting('linex.eligible_email', true) <> ''
        )
    )
);

CREATE POLICY github_verified_emails_insert_policy
ON linex.github_verified_emails
AS PERMISSIVE
FOR INSERT
TO PUBLIC
WITH CHECK (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
    AND linex.context_bootstrap_operation() = 'identity_refresh'
);

CREATE POLICY github_verified_emails_delete_policy
ON linex.github_verified_emails
AS PERMISSIVE
FOR DELETE
TO PUBLIC
USING (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
    AND linex.context_bootstrap_operation() = 'identity_refresh'
);

CREATE POLICY github_verified_emails_owner_maintenance_policy
ON linex.github_verified_emails
AS PERMISSIVE
FOR SELECT
TO PUBLIC
USING (
    current_user = pg_catalog.pg_get_userbyid(
        (SELECT relation.relowner FROM pg_catalog.pg_class relation
         WHERE relation.oid = 'linex.github_verified_emails'::regclass)
    )
);

CREATE POLICY oauth_authorization_attempts_context_policy
ON linex.oauth_authorization_attempts
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
    AND linex.context_bootstrap_operation() = 'oauth_protocol'
)
WITH CHECK (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
    AND linex.context_bootstrap_operation() = 'oauth_protocol'
);

CREATE POLICY oauth_completion_results_context_policy
ON linex.oauth_completion_results
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
    AND linex.context_bootstrap_operation() = 'oauth_protocol'
)
WITH CHECK (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
    AND linex.context_bootstrap_operation() = 'oauth_protocol'
);

CREATE POLICY sessions_context_policy
ON linex.sessions
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    linex.context_is_valid()
    AND (
        (
            pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
            AND linex.context_bootstrap_operation() IN ('oauth_protocol', 'session_protocol')
        )
        OR pg_catalog.current_setting('linex.context_mode', true) = 'platform_global'
    )
)
WITH CHECK (
    linex.context_is_valid()
    AND (
        (
            pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
            AND linex.context_bootstrap_operation() IN ('oauth_protocol', 'session_protocol')
        )
        OR pg_catalog.current_setting('linex.context_mode', true) = 'platform_global'
    )
);

CREATE POLICY sessions_owner_maintenance_policy
ON linex.sessions
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    current_user = pg_catalog.pg_get_userbyid(
        (SELECT relation.relowner FROM pg_catalog.pg_class relation
         WHERE relation.oid = 'linex.sessions'::regclass)
    )
)
WITH CHECK (
    current_user = pg_catalog.pg_get_userbyid(
        (SELECT relation.relowner FROM pg_catalog.pg_class relation
         WHERE relation.oid = 'linex.sessions'::regclass)
    )
);

CREATE POLICY oauth_rate_limit_buckets_context_policy
ON linex.oauth_rate_limit_buckets
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
    AND linex.context_bootstrap_operation() = 'rate_limit'
)
WITH CHECK (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'identity_bootstrap'
    AND linex.context_bootstrap_operation() = 'rate_limit'
);

CREATE FUNCTION linex.eligible_user_by_verified_email(scoped_normalized_email text)
RETURNS TABLE (
    id uuid,
    lifecycle_state text,
    login text,
    display_name text
)
LANGUAGE plpgsql
VOLATILE
SECURITY INVOKER
SET search_path = pg_catalog
AS $$
BEGIN
    IF NOT linex.context_is_valid()
       OR pg_catalog.current_setting('linex.context_mode', true) NOT IN (
           'tenant', 'platform_organization', 'platform_global'
       )
       OR (
           pg_catalog.current_setting('linex.context_mode', true) = 'tenant'
           AND (
               pg_catalog.current_setting('linex.system_actor', true) <> ''
               OR NOT linex.current_user_is_member(linex.context_organization_id())
           )
       )
       OR scoped_normalized_email IS NULL
       OR pg_catalog.octet_length(scoped_normalized_email) NOT BETWEEN 3 AND 320
       OR scoped_normalized_email <> pg_catalog.btrim(scoped_normalized_email)
       OR scoped_normalized_email ~ '[[:cntrl:]]'
       OR scoped_normalized_email <> pg_catalog.current_setting(
           'linex.eligible_email', true
       )
    THEN
        RAISE EXCEPTION 'invalid exact-email eligibility context'
            USING ERRCODE = '42501';
    END IF;

    RETURN QUERY
    SELECT account.id, account.lifecycle_state, identity.login, identity.display_name
    FROM linex.github_verified_emails email
    JOIN linex.users account ON account.id = email.user_id
    JOIN linex.github_identities identity ON identity.user_id = account.id
    WHERE email.normalized_email = scoped_normalized_email
    ORDER BY account.id
    LIMIT 2;
END;
$$;

DROP POLICY organizations_context_policy ON linex.organizations;
CREATE POLICY organizations_context_policy
ON linex.organizations
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    linex.context_is_valid()
    AND CASE pg_catalog.current_setting('linex.context_mode', true)
        WHEN 'user_self' THEN
            linex.context_user_is_active()
            AND linex.current_user_is_member(id)
        WHEN 'tenant' THEN
            id = linex.context_organization_id()
            AND lifecycle_state = 'active'
            AND (
                pg_catalog.current_setting('linex.system_actor', true) = 'manager'
                OR (
                    linex.context_user_is_active()
                    AND linex.current_user_is_member(id)
                )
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

DROP POLICY organization_memberships_context_policy ON linex.organization_memberships;
CREATE POLICY organization_memberships_context_policy
ON linex.organization_memberships
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    linex.context_is_valid()
    AND CASE pg_catalog.current_setting('linex.context_mode', true)
        WHEN 'user_self' THEN
            user_id = linex.context_user_id()
            AND linex.context_user_is_active()
        WHEN 'tenant' THEN
            organization_id = linex.context_organization_id()
            AND (
                (
                    pg_catalog.current_setting('linex.system_actor', true) = ''
                    AND linex.context_user_is_active()
                )
                OR (
                    pg_catalog.current_setting('linex.system_actor', true) = 'manager'
                    AND EXISTS (
                        SELECT 1 FROM linex.organizations organization
                        WHERE organization.id = organization_memberships.organization_id
                          AND organization.lifecycle_state = 'active'
                    )
                )
            )
        WHEN 'platform_organization' THEN organization_id = linex.context_organization_id()
        WHEN 'platform_global' THEN true
        ELSE false
    END
)
WITH CHECK (
    linex.context_is_valid()
    AND CASE pg_catalog.current_setting('linex.context_mode', true)
        WHEN 'tenant' THEN
            organization_id = linex.context_organization_id()
            AND (
                (
                    pg_catalog.current_setting('linex.system_actor', true) = ''
                    AND linex.context_user_is_active()
                )
                OR (
                    pg_catalog.current_setting('linex.system_actor', true) = 'manager'
                    AND EXISTS (
                        SELECT 1 FROM linex.organizations organization
                        WHERE organization.id = organization_memberships.organization_id
                          AND organization.lifecycle_state = 'active'
                    )
                )
            )
        WHEN 'platform_organization' THEN organization_id = linex.context_organization_id()
        WHEN 'platform_global' THEN true
        ELSE false
    END
);

DROP POLICY platform_idempotency_context_policy ON linex.platform_idempotency_records;
CREATE POLICY platform_idempotency_context_policy
ON linex.platform_idempotency_records
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'platform_global'
    AND actor_user_id = linex.try_uuid_v7(
        pg_catalog.current_setting('linex.platform_admin_id', true)
    )
)
WITH CHECK (
    linex.context_is_valid()
    AND pg_catalog.current_setting('linex.context_mode', true) = 'platform_global'
    AND actor_user_id = linex.try_uuid_v7(
        pg_catalog.current_setting('linex.platform_admin_id', true)
    )
);

DROP POLICY organization_idempotency_context_policy ON linex.organization_idempotency_records;
CREATE POLICY organization_idempotency_context_policy
ON linex.organization_idempotency_records
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    linex.context_is_valid()
    AND actor_user_id = COALESCE(
        linex.context_user_id(),
        linex.try_uuid_v7(pg_catalog.current_setting('linex.platform_admin_id', true))
    )
    AND linex.can_access_organization(organization_id)
)
WITH CHECK (
    linex.context_is_valid()
    AND actor_user_id = COALESCE(
        linex.context_user_id(),
        linex.try_uuid_v7(pg_catalog.current_setting('linex.platform_admin_id', true))
    )
    AND linex.can_access_organization(organization_id)
);

DROP POLICY projects_context_policy ON linex.projects;
CREATE POLICY projects_context_policy
ON linex.projects
AS PERMISSIVE
FOR SELECT
TO PUBLIC
USING (
    linex.context_is_valid()
    AND CASE pg_catalog.current_setting('linex.context_mode', true)
        WHEN 'user_self' THEN
            linex.context_user_is_active()
            AND linex.current_user_has_project_access(organization_id, id)
        WHEN 'tenant' THEN
            organization_id = linex.context_organization_id()
            AND EXISTS (
                SELECT 1 FROM linex.organizations organization
                WHERE organization.id = projects.organization_id
                  AND organization.lifecycle_state = 'active'
            )
            AND (
                pg_catalog.current_setting('linex.system_actor', true) = 'manager'
                OR (
                    linex.context_user_is_active()
                    AND linex.current_user_has_project_access(organization_id, id)
                )
            )
        WHEN 'platform_organization' THEN organization_id = linex.context_organization_id()
        ELSE false
    END
);

DROP POLICY project_role_assignments_context_policy ON linex.project_role_assignments;
CREATE POLICY project_role_assignments_context_policy
ON linex.project_role_assignments
AS PERMISSIVE
FOR ALL
TO PUBLIC
USING (
    linex.context_is_valid()
    AND CASE pg_catalog.current_setting('linex.context_mode', true)
        WHEN 'user_self' THEN
            linex.context_user_is_active()
            AND EXISTS (
                SELECT 1 FROM linex.organization_memberships membership
                WHERE membership.id = organization_membership_id
                  AND membership.organization_id = project_role_assignments.organization_id
                  AND membership.user_id = linex.context_user_id()
            )
        WHEN 'tenant' THEN
            organization_id = linex.context_organization_id()
            AND EXISTS (
                SELECT 1 FROM linex.organizations organization
                WHERE organization.id = project_role_assignments.organization_id
                  AND organization.lifecycle_state = 'active'
            )
            AND (
                pg_catalog.current_setting('linex.system_actor', true) = 'manager'
                OR (
                    linex.context_user_is_active()
                    AND (
                        linex.current_user_is_owner(organization_id)
                        OR EXISTS (
                            SELECT 1 FROM linex.organization_memberships membership
                            WHERE membership.id = organization_membership_id
                              AND membership.organization_id = project_role_assignments.organization_id
                              AND membership.user_id = linex.context_user_id()
                        )
                    )
                )
            )
        WHEN 'platform_organization' THEN organization_id = linex.context_organization_id()
        ELSE false
    END
)
WITH CHECK (
    linex.context_is_valid()
    AND CASE pg_catalog.current_setting('linex.context_mode', true)
        WHEN 'tenant' THEN
            organization_id = linex.context_organization_id()
            AND EXISTS (
                SELECT 1 FROM linex.organizations organization
                WHERE organization.id = project_role_assignments.organization_id
                  AND organization.lifecycle_state = 'active'
            )
            AND (
                pg_catalog.current_setting('linex.system_actor', true) = 'manager'
                OR (
                    linex.context_user_is_active()
                    AND linex.current_user_is_owner(organization_id)
                )
            )
        WHEN 'platform_organization' THEN organization_id = linex.context_organization_id()
        ELSE false
    END
);

REVOKE ALL ON FUNCTION linex.context_bootstrap_operation() FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.current_user_is_owner(uuid) FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.current_user_has_project_access(uuid, uuid) FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.context_user_is_active() FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.context_can_access_user(uuid) FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.eligible_user_by_verified_email(text) FROM PUBLIC;

GRANT EXECUTE ON FUNCTION linex.context_bootstrap_operation() TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.current_user_is_owner(uuid) TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.current_user_has_project_access(uuid, uuid) TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.context_user_is_active() TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.context_can_access_user(uuid) TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.eligible_user_by_verified_email(text) TO linex_runtime;
