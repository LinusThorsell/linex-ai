-- ADR-0023: connection deduplication is independent of project routing.
CREATE TABLE linex.provider_delivery_identities (
    organization_id uuid NOT NULL,
    provider text NOT NULL CHECK (provider IN ('plane','github')),
    plane_connection_id uuid,
    github_connection_id uuid,
    connection_id uuid GENERATED ALWAYS AS (COALESCE(plane_connection_id,github_connection_id)) STORED,
    provider_delivery_id text NOT NULL CHECK (octet_length(provider_delivery_id) BETWEEN 1 AND 256 AND provider_delivery_id !~ '[[:cntrl:]]'),
    event_kind text NOT NULL CHECK (octet_length(event_kind) BETWEEN 1 AND 256 AND event_kind !~ '[[:cntrl:]]'),
    provider_api_version text NOT NULL CHECK (octet_length(provider_api_version)<=128),
    source_version text NOT NULL CHECK (octet_length(source_version)<=128),
    body_sha256 bytea NOT NULL CHECK (octet_length(body_sha256)=32),
    received_at timestamptz NOT NULL,
    PRIMARY KEY (organization_id,connection_id,provider_delivery_id),
    CONSTRAINT provider_delivery_identities_metadata_key UNIQUE (organization_id,connection_id,provider_delivery_id,provider,event_kind,provider_api_version,source_version,body_sha256),
    FOREIGN KEY (organization_id,plane_connection_id) REFERENCES linex.plane_connections(organization_id,id),
    FOREIGN KEY (organization_id,github_connection_id) REFERENCES linex.github_connections(organization_id,id),
    CHECK ((provider='plane' AND plane_connection_id IS NOT NULL AND github_connection_id IS NULL) OR (provider='github' AND github_connection_id IS NOT NULL AND plane_connection_id IS NULL))
);
CREATE INDEX provider_delivery_identities_plane ON linex.provider_delivery_identities (organization_id,plane_connection_id);
CREATE INDEX provider_delivery_identities_github ON linex.provider_delivery_identities (organization_id,github_connection_id);

-- Preserve the IDs, timestamps and meaning of every existing project reference.
ALTER TABLE linex.task_deliveries DISABLE ROW LEVEL SECURITY;
INSERT INTO linex.provider_delivery_identities (organization_id,provider,plane_connection_id,github_connection_id,provider_delivery_id,event_kind,provider_api_version,source_version,body_sha256,received_at)
SELECT organization_id,provider,plane_connection_id,github_connection_id,provider_delivery_id,event_kind,COALESCE(provider_api_version,''),COALESCE(source_version,''),body_sha256,received_at FROM linex.task_deliveries;
ALTER TABLE linex.task_deliveries ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.task_deliveries FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.task_deliveries DROP CONSTRAINT task_deliveries_organization_id_connection_id_provider_deli_key;
ALTER TABLE linex.task_deliveries ADD CONSTRAINT task_deliveries_project_identity_key UNIQUE (organization_id,project_id,connection_id,provider_delivery_id);
ALTER TABLE linex.task_deliveries ADD COLUMN provider_api_identity text GENERATED ALWAYS AS (COALESCE(provider_api_version,'')) STORED;
ALTER TABLE linex.task_deliveries ADD COLUMN source_version_identity text GENERATED ALWAYS AS (COALESCE(source_version,'')) STORED;
ALTER TABLE linex.task_deliveries ADD CONSTRAINT task_deliveries_shared_identity FOREIGN KEY (organization_id,connection_id,provider_delivery_id,provider,event_kind,provider_api_identity,source_version_identity,body_sha256) REFERENCES linex.provider_delivery_identities (organization_id,connection_id,provider_delivery_id,provider,event_kind,provider_api_version,source_version,body_sha256);

ALTER TABLE linex.provider_delivery_identities ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.provider_delivery_identities FORCE ROW LEVEL SECURITY;
CREATE POLICY provider_delivery_identities_append ON linex.provider_delivery_identities FOR INSERT TO linex_runtime WITH CHECK (
    linex.context_is_valid() AND organization_id=linex.context_organization_id()
    AND EXISTS (
        SELECT 1 FROM linex.project_provider_mappings m
        JOIN linex.projects p ON p.organization_id=m.organization_id AND p.id=m.project_id
        WHERE m.organization_id=provider_delivery_identities.organization_id AND p.ordinary_access
        AND ((provider_delivery_identities.provider='plane' AND m.plane_connection_id=provider_delivery_identities.plane_connection_id)
          OR (provider_delivery_identities.provider='github' AND m.github_connection_id=provider_delivery_identities.github_connection_id))
        AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active'))
          OR (current_setting('linex.context_mode',true)='tenant'
            AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active')
            AND (current_setting('linex.system_actor',true)='manager'
              OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id)
                OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships mbr ON mbr.id=a.organization_membership_id AND mbr.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND mbr.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))
    )
);
REVOKE ALL ON linex.provider_delivery_identities FROM PUBLIC;
GRANT INSERT ON linex.provider_delivery_identities TO linex_runtime;
