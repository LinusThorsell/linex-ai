ALTER TABLE linex.organizations
    ADD COLUMN authorization_generation bigint NOT NULL DEFAULT 1,
    ADD CONSTRAINT organizations_authorization_generation_positive CHECK (
        authorization_generation >= 1
    );

ALTER TABLE linex.organizations
    ALTER COLUMN authorization_generation DROP DEFAULT;

CREATE TABLE linex.projects (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL REFERENCES linex.organizations(id),
    created_by_user_id uuid NOT NULL REFERENCES linex.users(id),
    created_at timestamptz NOT NULL,
    CONSTRAINT projects_id_uuid_v7 CHECK (
        pg_catalog.uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint
    ),
    CONSTRAINT projects_id_organization_unique UNIQUE (id, organization_id)
);

CREATE INDEX projects_organization_page
ON linex.projects (organization_id, created_at, id);

CREATE INDEX projects_created_by_user
ON linex.projects (created_by_user_id);

CREATE TABLE linex.project_role_assignments (
    id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    organization_membership_id uuid NOT NULL,
    role text NOT NULL,
    revision bigint NOT NULL,
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    CONSTRAINT project_role_assignments_id_uuid_v7 CHECK (
        pg_catalog.uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint
    ),
    CONSTRAINT project_role_assignments_role_known CHECK (
        role IN ('operator', 'developer', 'viewer')
    ),
    CONSTRAINT project_role_assignments_revision_positive CHECK (revision >= 1),
    CONSTRAINT project_role_assignments_updated_order CHECK (updated_at >= created_at),
    CONSTRAINT project_role_assignments_project_fk
        FOREIGN KEY (project_id, organization_id)
        REFERENCES linex.projects(id, organization_id),
    CONSTRAINT project_role_assignments_membership_fk
        FOREIGN KEY (organization_membership_id, organization_id)
        REFERENCES linex.organization_memberships(id, organization_id),
    CONSTRAINT project_role_assignments_membership_project_unique
        UNIQUE (project_id, organization_membership_id)
);

CREATE INDEX project_role_assignments_project_page
ON linex.project_role_assignments (project_id, created_at, id);

CREATE INDEX project_role_assignments_membership_cleanup
ON linex.project_role_assignments (organization_id, organization_membership_id, id);

CREATE INDEX project_role_assignments_organization_project
ON linex.project_role_assignments (organization_id, project_id, id);

CREATE FUNCTION linex.enforce_assignable_project_membership()
RETURNS trigger
LANGUAGE plpgsql
VOLATILE
SECURITY DEFINER
SET search_path = pg_catalog
AS $$
DECLARE membership_role text;
DECLARE user_lifecycle text;
BEGIN
    SELECT membership.role, account.lifecycle_state
      INTO membership_role, user_lifecycle
      FROM linex.organization_memberships membership
      JOIN linex.users account ON account.id = membership.user_id
     WHERE membership.id = NEW.organization_membership_id
       AND membership.organization_id = NEW.organization_id
     FOR KEY SHARE OF membership, account;

    IF membership_role IS DISTINCT FROM 'member'
       OR user_lifecycle IS DISTINCT FROM 'active'
    THEN
        RAISE EXCEPTION 'project role target is not assignable'
            USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER project_role_assignments_assignable_membership
BEFORE INSERT OR UPDATE
ON linex.project_role_assignments
FOR EACH ROW EXECUTE FUNCTION linex.enforce_assignable_project_membership();

CREATE FUNCTION linex.enforce_owner_has_no_project_assignments()
RETURNS trigger
LANGUAGE plpgsql
VOLATILE
SECURITY DEFINER
SET search_path = pg_catalog
AS $$
BEGIN
    IF NEW.role = 'owner' AND OLD.role IS DISTINCT FROM NEW.role AND EXISTS (
        SELECT 1
          FROM linex.project_role_assignments assignment
         WHERE assignment.organization_id = NEW.organization_id
           AND assignment.organization_membership_id = NEW.id
    ) THEN
        RAISE EXCEPTION 'owner membership retains project assignments'
            USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER organization_memberships_owner_has_no_project_assignments
BEFORE UPDATE OF role ON linex.organization_memberships
FOR EACH ROW EXECUTE FUNCTION linex.enforce_owner_has_no_project_assignments();

ALTER TABLE linex.audit_events
    ADD COLUMN project_id uuid,
    ADD CONSTRAINT audit_events_project_fk
        FOREIGN KEY (project_id, organization_id)
        REFERENCES linex.projects(id, organization_id),
    ADD CONSTRAINT audit_events_project_scope_consistent CHECK (
        project_id IS NULL OR organization_id IS NOT NULL
    );

ALTER TABLE linex.audit_events
    DROP CONSTRAINT audit_events_target_known,
    ADD CONSTRAINT audit_events_target_known CHECK (
        target_type IN (
            'configuration_collection', 'organization_collection', 'membership_collection',
            'project_role_assignment_collection', 'organization', 'membership', 'user',
            'project_role_assignment'
        )
    ),
    DROP CONSTRAINT audit_events_target_consistent,
    ADD CONSTRAINT audit_events_target_consistent CHECK (
        (target_type IN ('configuration_collection', 'organization_collection', 'membership_collection', 'project_role_assignment_collection') AND target_id IS NULL)
        OR (target_type IN ('organization', 'membership', 'user', 'project_role_assignment') AND target_id IS NOT NULL)
    ),
    ADD CONSTRAINT audit_events_project_action_consistent CHECK (
        (action IN (
            'project_roles.list_as_admin', 'project_role.add', 'project_role.change',
            'project_role.remove', 'project_role.implicit_revoke'
        )) = (project_id IS NOT NULL)
    );

CREATE INDEX audit_events_project_time
ON linex.audit_events (project_id, occurred_at, id)
WHERE project_id IS NOT NULL;

ALTER TABLE linex.projects ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.projects FORCE ROW LEVEL SECURITY;

CREATE POLICY projects_context_policy
ON linex.projects
AS PERMISSIVE
FOR SELECT
TO linex_runtime
USING (
    linex.context_is_valid()
    AND CASE pg_catalog.current_setting('linex.context_mode', true)
        WHEN 'user_self' THEN linex.current_user_is_member(organization_id)
        WHEN 'tenant' THEN
            organization_id = linex.context_organization_id()
            AND linex.can_access_organization(organization_id)
            AND EXISTS (
                SELECT 1 FROM linex.organizations organization
                WHERE organization.id = projects.organization_id
                  AND organization.lifecycle_state = 'active'
            )
        WHEN 'platform_organization' THEN organization_id = linex.context_organization_id()
        WHEN 'platform_global' THEN true
        ELSE false
    END
);

ALTER TABLE linex.project_role_assignments ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_role_assignments FORCE ROW LEVEL SECURITY;

CREATE POLICY project_role_assignments_context_policy
ON linex.project_role_assignments
AS PERMISSIVE
FOR ALL
TO linex_runtime
USING (
    linex.context_is_valid()
    AND CASE pg_catalog.current_setting('linex.context_mode', true)
        WHEN 'user_self' THEN EXISTS (
            SELECT 1 FROM linex.organization_memberships membership
            WHERE membership.id = organization_membership_id
              AND membership.organization_id = organization_id
              AND membership.user_id = linex.context_user_id()
        )
        WHEN 'tenant' THEN
            organization_id = linex.context_organization_id()
            AND linex.can_access_organization(organization_id)
            AND EXISTS (
                SELECT 1 FROM linex.organizations organization
                WHERE organization.id = project_role_assignments.organization_id
                  AND organization.lifecycle_state = 'active'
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
            AND linex.can_access_organization(organization_id)
            AND EXISTS (
                SELECT 1 FROM linex.organizations organization
                WHERE organization.id = project_role_assignments.organization_id
                  AND organization.lifecycle_state = 'active'
            )
        WHEN 'platform_organization' THEN organization_id = linex.context_organization_id()
        ELSE false
    END
);

CREATE FUNCTION linex.delete_expired_project_role_idempotency(
    scoped_organization_id uuid,
    scoped_actor_user_id uuid,
    scoped_operation text,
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
            'tenant', 'platform_organization'
        )
        OR scoped_organization_id IS DISTINCT FROM linex.context_organization_id()
        OR NOT linex.can_access_organization(scoped_organization_id)
        OR scoped_actor_user_id IS DISTINCT FROM COALESCE(
            linex.context_user_id(),
            linex.try_uuid_v7(pg_catalog.current_setting('linex.platform_admin_id', true))
        )
        OR scoped_operation NOT IN ('project_role.add.owner', 'project_role.add.admin')
        OR pg_catalog.octet_length(scoped_key_hash) <> 32
    THEN
        RAISE EXCEPTION 'invalid scoped idempotency deletion' USING ERRCODE = '42501';
    END IF;

    DELETE FROM linex.organization_idempotency_records
    WHERE organization_id = scoped_organization_id
      AND actor_user_id = scoped_actor_user_id
      AND operation = scoped_operation
      AND key_hash = scoped_key_hash
      AND expires_at <= pg_catalog.transaction_timestamp();
    GET DIAGNOSTICS deleted_rows = ROW_COUNT;
    RETURN deleted_rows;
END;
$$;

REVOKE ALL ON TABLE linex.projects FROM PUBLIC;
REVOKE ALL ON TABLE linex.project_role_assignments FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.enforce_assignable_project_membership() FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.enforce_owner_has_no_project_assignments() FROM PUBLIC;
REVOKE ALL ON FUNCTION linex.delete_expired_project_role_idempotency(uuid, uuid, text, bytea) FROM PUBLIC;

GRANT SELECT ON TABLE linex.projects TO linex_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE linex.project_role_assignments TO linex_runtime;
GRANT EXECUTE ON FUNCTION linex.delete_expired_project_role_idempotency(uuid, uuid, text, bytea) TO linex_runtime;
