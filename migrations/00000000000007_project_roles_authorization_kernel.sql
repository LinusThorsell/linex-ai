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
    membership_role text NOT NULL,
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
    CONSTRAINT project_role_assignments_membership_role_member CHECK (
        membership_role = 'member'
    ),
    CONSTRAINT project_role_assignments_revision_positive CHECK (revision >= 1),
    CONSTRAINT project_role_assignments_updated_order CHECK (updated_at >= created_at),
    CONSTRAINT project_role_assignments_project_fk
        FOREIGN KEY (project_id, organization_id)
        REFERENCES linex.projects(id, organization_id),
    CONSTRAINT project_role_assignments_membership_fk
        FOREIGN KEY (organization_membership_id, organization_id, membership_role)
        REFERENCES linex.organization_memberships(id, organization_id, role),
    CONSTRAINT project_role_assignments_membership_project_unique
        UNIQUE (project_id, organization_membership_id)
);

CREATE INDEX project_role_assignments_project_page
ON linex.project_role_assignments (project_id, created_at, id);

CREATE INDEX project_role_assignments_membership_cleanup
ON linex.project_role_assignments (
    organization_id,
    organization_membership_id,
    project_id,
    id
);

CREATE INDEX project_role_assignments_organization_project
ON linex.project_role_assignments (organization_id, project_id, id);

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

REVOKE ALL ON TABLE linex.projects FROM PUBLIC;
REVOKE ALL ON TABLE linex.project_role_assignments FROM PUBLIC;

GRANT SELECT ON TABLE linex.projects TO linex_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON TABLE linex.project_role_assignments TO linex_runtime;
