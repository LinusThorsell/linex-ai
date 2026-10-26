-- M3.2: tenant connections, immutable envelopes, fenced checks and shared budgets.
-- No stored business behavior; all transitions are explicit Rust decisions.
CREATE TABLE linex.credential_key_references (
    key_version text PRIMARY KEY CHECK (octet_length(key_version) BETWEEN 1 AND 128)
);
REVOKE ALL ON linex.credential_key_references FROM PUBLIC;
GRANT SELECT, INSERT ON linex.credential_key_references TO linex_runtime;

CREATE TABLE linex.plane_connections (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL REFERENCES linex.organizations(id),
    display_name text NOT NULL CHECK (octet_length(display_name) BETWEEN 1 AND 128 AND display_name !~ '[[:cntrl:]]'),
    workspace_slug text NOT NULL CHECK (octet_length(workspace_slug) BETWEEN 1 AND 80 AND workspace_slug ~ '^[a-z0-9]([a-z0-9-]*[a-z0-9])?$'),
    revision bigint NOT NULL CHECK (revision > 0),
    current_version_id uuid NOT NULL,
    check_sequence bigint NOT NULL CHECK (check_sequence >= 0),
    created_at timestamptz NOT NULL,
    removed_at timestamptz CHECK (removed_at >= created_at),
    UNIQUE (organization_id, id),
    UNIQUE (organization_id, id, current_version_id)
);
CREATE INDEX plane_connections_page ON linex.plane_connections (organization_id, id) WHERE removed_at IS NULL;
CREATE INDEX plane_connections_version ON linex.plane_connections (organization_id, id, current_version_id);

CREATE TABLE linex.plane_credential_versions (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    credential_type text NOT NULL CHECK (credential_type = 'ticket_api_key'),
    algorithm text NOT NULL CHECK (algorithm = 'AES-256-GCM'),
    key_version text NOT NULL REFERENCES linex.credential_key_references(key_version),
    nonce bytea NOT NULL CHECK (octet_length(nonce) = 12),
    ciphertext bytea NOT NULL CHECK (octet_length(ciphertext) BETWEEN 17 AND 4112),
    created_at timestamptz NOT NULL,
    UNIQUE (organization_id, connection_id, id),
    UNIQUE (key_version, nonce),
    FOREIGN KEY (organization_id, connection_id) REFERENCES linex.plane_connections(organization_id, id) DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX plane_credential_versions_key ON linex.plane_credential_versions (key_version);
ALTER TABLE linex.plane_connections ADD CONSTRAINT plane_connections_current_version_fk
    FOREIGN KEY (organization_id, id, current_version_id) REFERENCES linex.plane_credential_versions(organization_id, connection_id, id) DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE linex.plane_connection_operations (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    credential_version_id uuid NOT NULL,
    connection_revision bigint NOT NULL CHECK (connection_revision > 0),
    sequence bigint NOT NULL CHECK (sequence > 0),
    actor_user_id uuid NOT NULL REFERENCES linex.users(id),
    administrative boolean NOT NULL,
    kind text NOT NULL CHECK (kind IN ('test', 'discover')),
    workspace_slug text NOT NULL CHECK (octet_length(workspace_slug) BETWEEN 1 AND 80 AND workspace_slug ~ '^[a-z0-9]([a-z0-9-]*[a-z0-9])?$'),
    state text NOT NULL CHECK (state IN ('pending', 'running', 'succeeded', 'failed', 'canceled')),
    fence bigint NOT NULL CHECK (fence >= 0),
    attempts integer NOT NULL CHECK (attempts BETWEEN 0 AND 4),
    lease_until timestamptz,
    retry_at timestamptz,
    health text NOT NULL CHECK (health IN ('unchecked', 'healthy', 'denied', 'missing', 'rate_limited', 'unavailable', 'invalid_response')),
    complete boolean NOT NULL,
    created_at timestamptz NOT NULL,
    finished_at timestamptz CHECK (finished_at >= created_at),
    CHECK ((state IN ('succeeded', 'failed', 'canceled')) = (finished_at IS NOT NULL)),
    CHECK ((state = 'running') = (lease_until IS NOT NULL)),
    CHECK (NOT complete OR (state = 'succeeded' AND kind = 'discover')),
    UNIQUE (organization_id, connection_id, id),
    UNIQUE (organization_id, connection_id, sequence),
    CONSTRAINT plane_operations_observation_binding UNIQUE (organization_id, connection_id, id, credential_version_id, connection_revision, sequence),
    FOREIGN KEY (organization_id, connection_id, credential_version_id) REFERENCES linex.plane_credential_versions(organization_id, connection_id, id)
);
CREATE INDEX plane_connection_operations_actor ON linex.plane_connection_operations (actor_user_id);
CREATE INDEX plane_connection_operations_versions ON linex.plane_connection_operations (organization_id, connection_id, credential_version_id);
CREATE INDEX plane_connection_operations_recovery ON linex.plane_connection_operations (organization_id, connection_id, state, retry_at, lease_until);

CREATE TABLE linex.plane_discovered_projects (
    organization_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    operation_id uuid NOT NULL,
    external_id text NOT NULL CHECK (octet_length(external_id) = 36 AND external_id ~ '^[0-9a-f-]+$'),
    display_name text NOT NULL CHECK (octet_length(display_name) BETWEEN 1 AND 128 AND display_name !~ '[[:cntrl:]]'),
    PRIMARY KEY (organization_id, connection_id, operation_id, external_id),
    FOREIGN KEY (organization_id, connection_id, operation_id) REFERENCES linex.plane_connection_operations(organization_id, connection_id, id)
);

CREATE TABLE linex.plane_connection_observations (
    organization_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    operation_id uuid NOT NULL,
    credential_version_id uuid NOT NULL,
    connection_revision bigint NOT NULL,
    sequence bigint NOT NULL,
    health text NOT NULL CHECK (health IN ('healthy', 'denied', 'missing', 'rate_limited', 'unavailable', 'invalid_response')),
    checked_at timestamptz NOT NULL,
    retry_at timestamptz,
    PRIMARY KEY (organization_id, connection_id, operation_id),
    FOREIGN KEY (organization_id, connection_id, operation_id) REFERENCES linex.plane_connection_operations(organization_id, connection_id, id),
    FOREIGN KEY (organization_id, connection_id, credential_version_id) REFERENCES linex.plane_credential_versions(organization_id, connection_id, id),
    CONSTRAINT plane_observations_operation_binding FOREIGN KEY (organization_id, connection_id, operation_id, credential_version_id, connection_revision, sequence) REFERENCES linex.plane_connection_operations(organization_id, connection_id, id, credential_version_id, connection_revision, sequence)
);
CREATE INDEX plane_connection_observations_latest ON linex.plane_connection_observations (organization_id, connection_id, connection_revision, credential_version_id, sequence DESC);

CREATE TABLE linex.plane_connection_limits (
    organization_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    remaining integer NOT NULL CHECK (remaining >= 0),
    resets_at timestamptz NOT NULL,
    blocked_until timestamptz NOT NULL,
    generation bigint NOT NULL CHECK (generation >= 0),
    PRIMARY KEY (organization_id, connection_id),
    FOREIGN KEY (organization_id, connection_id) REFERENCES linex.plane_connections(organization_id, id)
);

CREATE TABLE linex.plane_connection_idempotency (
    organization_id uuid NOT NULL REFERENCES linex.organizations(id),
    actor_user_id uuid NOT NULL REFERENCES linex.users(id),
    operation text NOT NULL CHECK (operation IN ('connection.create', 'connection.check')),
    key_hash bytea NOT NULL CHECK (octet_length(key_hash) = 32),
    fingerprint bytea NOT NULL CHECK (octet_length(fingerprint) = 32),
    connection_id uuid NOT NULL,
    operation_id uuid,
    expires_at timestamptz NOT NULL,
    PRIMARY KEY (organization_id, actor_user_id, operation, key_hash),
    FOREIGN KEY (organization_id, connection_id) REFERENCES linex.plane_connections(organization_id, id),
    FOREIGN KEY (organization_id, connection_id, operation_id) REFERENCES linex.plane_connection_operations(organization_id, connection_id, id),
    CHECK ((operation = 'connection.create') = (operation_id IS NULL))
);
CREATE INDEX plane_connection_idempotency_actor ON linex.plane_connection_idempotency (actor_user_id);
CREATE INDEX plane_connection_idempotency_connection ON linex.plane_connection_idempotency (organization_id, connection_id);
CREATE INDEX plane_connection_idempotency_operation ON linex.plane_connection_idempotency (organization_id, connection_id, operation_id);
CREATE INDEX plane_connection_idempotency_expiry ON linex.plane_connection_idempotency (expires_at);

ALTER TABLE linex.plane_connections ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_connections FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_credential_versions ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_credential_versions FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_connection_operations ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_connection_operations FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_discovered_projects ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_discovered_projects FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_connection_observations ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_connection_observations FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_connection_limits ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_connection_limits FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_connection_idempotency ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_connection_idempotency FORCE ROW LEVEL SECURITY;

-- Exact tenant/Owner or explicit platform-organization authority, never routing alone.
CREATE POLICY plane_connections_owner ON linex.plane_connections TO linex_runtime
USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))))
WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY plane_credential_versions_owner ON linex.plane_credential_versions TO linex_runtime
USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))))
WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY plane_connection_operations_owner ON linex.plane_connection_operations TO linex_runtime
USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))))
WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY plane_discovered_projects_owner ON linex.plane_discovered_projects TO linex_runtime
USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))))
WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY plane_connection_observations_owner ON linex.plane_connection_observations TO linex_runtime
USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))))
WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY plane_connection_limits_owner ON linex.plane_connection_limits TO linex_runtime
USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))))
WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY plane_connection_idempotency_owner ON linex.plane_connection_idempotency TO linex_runtime
USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))) AND actor_user_id = COALESCE(linex.context_user_id(), linex.try_uuid_v7(current_setting('linex.platform_admin_id', true))))
WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))) AND actor_user_id = COALESCE(linex.context_user_id(), linex.try_uuid_v7(current_setting('linex.platform_admin_id', true))));

REVOKE ALL ON linex.plane_connections, linex.plane_credential_versions, linex.plane_connection_operations, linex.plane_discovered_projects, linex.plane_connection_observations, linex.plane_connection_limits, linex.plane_connection_idempotency FROM PUBLIC;
GRANT SELECT, INSERT ON linex.plane_connections, linex.plane_credential_versions, linex.plane_connection_operations, linex.plane_discovered_projects, linex.plane_connection_observations, linex.plane_connection_limits, linex.plane_connection_idempotency TO linex_runtime;
GRANT UPDATE (revision, removed_at, check_sequence) ON linex.plane_connections TO linex_runtime;
GRANT UPDATE (state, fence, attempts, lease_until, retry_at, health, complete, finished_at) ON linex.plane_connection_operations TO linex_runtime;
GRANT UPDATE (remaining, resets_at, blocked_until, generation) ON linex.plane_connection_limits TO linex_runtime;
GRANT DELETE ON linex.plane_connection_idempotency TO linex_runtime;

ALTER TABLE linex.audit_events DROP CONSTRAINT audit_events_target_known;
ALTER TABLE linex.audit_events ADD CONSTRAINT audit_events_target_known CHECK (target_type IN ('configuration_collection', 'organization_collection', 'membership_collection', 'project_role_assignment_collection', 'organization', 'membership', 'user', 'project_role_assignment', 'provider_connection', 'connection_operation'));
ALTER TABLE linex.audit_events DROP CONSTRAINT audit_events_target_consistent;
ALTER TABLE linex.audit_events ADD CONSTRAINT audit_events_target_consistent CHECK ((target_type IN ('configuration_collection', 'organization_collection', 'membership_collection', 'project_role_assignment_collection') AND target_id IS NULL) OR (target_type IN ('organization', 'membership', 'user', 'project_role_assignment', 'provider_connection', 'connection_operation') AND target_id IS NOT NULL));
