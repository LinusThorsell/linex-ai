-- M3.3: App ownership proofs, selected repository mappings and scoped health.
-- Rust owns validation, authority, leases, transitions and cleanup policy.
-- Migrations 1-9 are immutable. No stored routine or business trigger is added.
CREATE TABLE linex.github_connections (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL REFERENCES linex.organizations(id),
    app_id bigint NOT NULL CHECK (app_id > 0),
    installation_id bigint NOT NULL CHECK (installation_id > 0),
    display_name text NOT NULL CHECK (octet_length(display_name) BETWEEN 1 AND 128 AND display_name !~ '[[:cntrl:]]'),
    account_id bigint CHECK (account_id > 0),
    account_name text CHECK (octet_length(account_name) BETWEEN 1 AND 128 AND account_name !~ '[[:cntrl:]]'),
    state text NOT NULL CHECK (state IN ('pending','active','invalid','removed')),
    revision bigint NOT NULL CHECK (revision > 0),
    generation bigint NOT NULL CHECK (generation >= 0),
    check_sequence bigint NOT NULL CHECK (check_sequence >= 0),
    created_at timestamptz NOT NULL,
    verified_at timestamptz CHECK (verified_at >= created_at),
    removed_at timestamptz CHECK (removed_at >= created_at),
    CHECK ((account_id IS NULL) = (account_name IS NULL)),
    CHECK (state <> 'active' OR (verified_at IS NOT NULL AND account_id IS NOT NULL)),
    CHECK ((state = 'removed') = (removed_at IS NOT NULL)),
    UNIQUE (organization_id, id),
    UNIQUE (organization_id, id, app_id, installation_id)
);
CREATE UNIQUE INDEX github_connections_active_installation ON linex.github_connections (organization_id, app_id, installation_id) WHERE removed_at IS NULL;
CREATE INDEX github_connections_page ON linex.github_connections (organization_id, id) WHERE removed_at IS NULL;

CREATE TABLE linex.github_connection_operations (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('authorize','inspect')),
    repository_id bigint CHECK (repository_id > 0),
    connection_revision bigint NOT NULL CHECK (connection_revision > 0),
    connection_generation bigint NOT NULL CHECK (connection_generation >= 0),
    sequence bigint NOT NULL CHECK (sequence > 0),
    actor_user_id uuid NOT NULL REFERENCES linex.users(id),
    github_user_id bigint NOT NULL CHECK (github_user_id > 0),
    administrative boolean NOT NULL,
    state text NOT NULL CHECK (state IN ('pending','running','succeeded','failed','canceled')),
    health text NOT NULL CHECK (health IN ('unchecked','ready','permission_missing','archived','disabled','empty','denied','missing','rate_limited','unavailable','invalid_response','verification_required','removed','forbidden')),
    fence bigint NOT NULL CHECK (fence >= 0),
    attempts integer NOT NULL CHECK (attempts BETWEEN 0 AND 4),
    lease_until timestamptz,
    retry_at timestamptz,
    created_at timestamptz NOT NULL,
    expires_at timestamptz,
    finished_at timestamptz CHECK (finished_at >= created_at),
    material_id uuid CHECK (material_id IS NULL OR uuid_extract_version(material_id) IS NOT DISTINCT FROM 7::smallint),
    state_hash bytea,
    browser_binding_hash bytea,
    algorithm text,
    key_version text REFERENCES linex.credential_key_references(key_version),
    nonce bytea,
    ciphertext bytea,
    CHECK ((state IN ('succeeded','failed','canceled')) = (finished_at IS NOT NULL)),
    CHECK ((state = 'running') = (lease_until IS NOT NULL)),
    CHECK (health <> 'ready' OR state = 'succeeded'),
    CHECK ((kind = 'inspect') = (repository_id IS NOT NULL)),
    CHECK ((kind = 'authorize' AND expires_at IS NOT NULL AND expires_at > created_at AND expires_at <= created_at + interval '10 minutes' AND material_id IS NOT NULL AND state_hash IS NOT NULL AND browser_binding_hash IS NOT NULL AND octet_length(state_hash) = 32 AND octet_length(browser_binding_hash) = 32) OR (kind = 'inspect' AND expires_at IS NULL AND material_id IS NULL AND state_hash IS NULL AND browser_binding_hash IS NULL)),
    CHECK ((kind = 'authorize' AND state = 'pending' AND algorithm IS NOT NULL AND algorithm = 'AES-256-GCM' AND key_version IS NOT NULL AND nonce IS NOT NULL AND ciphertext IS NOT NULL AND octet_length(nonce) = 12 AND octet_length(ciphertext) = 146) OR ((kind <> 'authorize' OR state <> 'pending') AND algorithm IS NULL AND key_version IS NULL AND nonce IS NULL AND ciphertext IS NULL)),
    UNIQUE (organization_id, connection_id, id),
    UNIQUE (organization_id, connection_id, sequence),
    UNIQUE (key_version,nonce),
    CONSTRAINT github_operation_repository_binding UNIQUE (organization_id,connection_id,id,repository_id),
    FOREIGN KEY (organization_id, connection_id) REFERENCES linex.github_connections(organization_id,id)
);
CREATE INDEX github_connection_operations_actor ON linex.github_connection_operations (actor_user_id);
CREATE INDEX github_connection_operations_key ON linex.github_connection_operations (key_version);
CREATE INDEX github_connection_operations_recovery ON linex.github_connection_operations (organization_id,connection_id,state,retry_at,lease_until);
CREATE INDEX github_connection_operations_repository ON linex.github_connection_operations (organization_id,connection_id,repository_id,sequence DESC);

CREATE TABLE linex.github_repositories (
    organization_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    external_id bigint NOT NULL CHECK (external_id > 0),
    display_name text NOT NULL CHECK (octet_length(display_name) BETWEEN 1 AND 256 AND display_name !~ '[[:cntrl:]]'),
    default_branch text CHECK (octet_length(default_branch) BETWEEN 1 AND 256 AND default_branch !~ '[[:cntrl:]]'),
    archived boolean NOT NULL,
    disabled boolean NOT NULL,
    health text NOT NULL CHECK (health IN ('unchecked','ready','permission_missing','archived','disabled','empty','denied','missing','rate_limited','unavailable','invalid_response','verification_required','removed','forbidden')),
    verified_operation_id uuid NOT NULL,
    latest_operation_id uuid,
    checked_at timestamptz,
    invalidated_at timestamptz,
    CHECK (health <> 'ready' OR invalidated_at IS NULL),
    PRIMARY KEY (organization_id,connection_id,external_id),
    FOREIGN KEY (organization_id,connection_id) REFERENCES linex.github_connections(organization_id,id),
    FOREIGN KEY (organization_id,connection_id,verified_operation_id) REFERENCES linex.github_connection_operations(organization_id,connection_id,id),
    FOREIGN KEY (organization_id,connection_id,latest_operation_id,external_id) REFERENCES linex.github_connection_operations(organization_id,connection_id,id,repository_id)
);
CREATE INDEX github_repositories_verification ON linex.github_repositories (organization_id,connection_id,verified_operation_id);
CREATE INDEX github_repositories_latest_operation ON linex.github_repositories (organization_id,connection_id,latest_operation_id,external_id);
ALTER TABLE linex.github_connection_operations ADD CONSTRAINT github_operation_repository_fk FOREIGN KEY (organization_id,connection_id,repository_id) REFERENCES linex.github_repositories(organization_id,connection_id,external_id) DEFERRABLE INITIALLY DEFERRED;

CREATE TABLE linex.github_repository_selections (
    organization_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    operation_id uuid NOT NULL,
    repository_id bigint NOT NULL CHECK (repository_id > 0),
    display_name text NOT NULL CHECK (octet_length(display_name) BETWEEN 1 AND 256 AND display_name !~ '[[:cntrl:]]'),
    default_branch text CHECK (octet_length(default_branch) BETWEEN 1 AND 256 AND default_branch !~ '[[:cntrl:]]'),
    archived boolean NOT NULL,
    disabled boolean NOT NULL,
    PRIMARY KEY (organization_id,connection_id,operation_id,repository_id),
    FOREIGN KEY (organization_id,connection_id,operation_id) REFERENCES linex.github_connection_operations(organization_id,connection_id,id),
    FOREIGN KEY (organization_id,connection_id,repository_id) REFERENCES linex.github_repositories(organization_id,connection_id,external_id)
);
CREATE INDEX github_repository_selections_repository ON linex.github_repository_selections (organization_id,connection_id,repository_id,operation_id);

CREATE TABLE linex.github_connection_observations (
    organization_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    operation_id uuid NOT NULL,
    repository_id bigint CHECK (repository_id > 0),
    health text NOT NULL CHECK (health IN ('unchecked','ready','permission_missing','archived','disabled','empty','denied','missing','rate_limited','unavailable','invalid_response','verification_required','removed','forbidden')),
    observed_at timestamptz NOT NULL,
    retry_at timestamptz,
    PRIMARY KEY (organization_id,connection_id,operation_id),
    FOREIGN KEY (organization_id,connection_id,operation_id) REFERENCES linex.github_connection_operations(organization_id,connection_id,id),
    FOREIGN KEY (organization_id,connection_id,operation_id,repository_id) REFERENCES linex.github_connection_operations(organization_id,connection_id,id,repository_id)
);
CREATE INDEX github_connection_observations_repository ON linex.github_connection_observations (organization_id,connection_id,repository_id,observed_at DESC);

CREATE TABLE linex.github_permission_observations (
    organization_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    operation_id uuid NOT NULL,
    permission text NOT NULL CHECK (permission IN ('metadata','contents','pull_requests','issues','checks','commit_statuses','actions','workflows')),
    level text NOT NULL CHECK (level IN ('read','write')),
    missing boolean NOT NULL,
    PRIMARY KEY (organization_id,connection_id,operation_id,permission,missing),
    FOREIGN KEY (organization_id,connection_id,operation_id) REFERENCES linex.github_connection_observations(organization_id,connection_id,operation_id)
);

CREATE TABLE linex.github_connection_idempotency (
    organization_id uuid NOT NULL,
    actor_user_id uuid NOT NULL REFERENCES linex.users(id),
    operation text NOT NULL CHECK (operation IN ('github.authorize','github.check')),
    key_hash bytea NOT NULL CHECK (octet_length(key_hash) = 32),
    fingerprint bytea NOT NULL CHECK (octet_length(fingerprint) = 32),
    connection_id uuid NOT NULL,
    operation_id uuid NOT NULL,
    expires_at timestamptz NOT NULL,
    PRIMARY KEY (organization_id,actor_user_id,operation,key_hash),
    FOREIGN KEY (organization_id,connection_id,operation_id) REFERENCES linex.github_connection_operations(organization_id,connection_id,id)
);
CREATE INDEX github_connection_idempotency_actor ON linex.github_connection_idempotency (actor_user_id);
CREATE INDEX github_connection_idempotency_operation ON linex.github_connection_idempotency (organization_id,connection_id,operation_id);
CREATE INDEX github_connection_idempotency_expiry ON linex.github_connection_idempotency (expires_at);

-- Minimal non-secret shared coordination metadata for an installation budget.
CREATE TABLE linex.github_installation_budgets (
    app_id bigint NOT NULL CHECK (app_id > 0),
    installation_id bigint NOT NULL CHECK (installation_id > 0),
    remaining integer NOT NULL CHECK (remaining >= 0),
    resets_at timestamptz NOT NULL,
    blocked_until timestamptz NOT NULL,
    generation bigint NOT NULL CHECK (generation >= 0),
    PRIMARY KEY (app_id,installation_id)
);

-- Authorization before installation ownership consumes only the actor's budget.
CREATE TABLE linex.github_app_user_budgets (
    app_id bigint NOT NULL CHECK (app_id > 0),
    github_user_id bigint NOT NULL CHECK (github_user_id > 0),
    remaining integer NOT NULL CHECK (remaining >= 0),
    resets_at timestamptz NOT NULL,
    blocked_until timestamptz NOT NULL,
    generation bigint NOT NULL CHECK (generation >= 0),
    PRIMARY KEY (app_id,github_user_id)
);

-- A verified event may resolve only this routing metadata before selecting a tenant.
CREATE TABLE linex.github_installation_routes (
    organization_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    app_id bigint NOT NULL,
    installation_id bigint NOT NULL,
    PRIMARY KEY (organization_id,connection_id),
    FOREIGN KEY (organization_id,connection_id,app_id,installation_id) REFERENCES linex.github_connections(organization_id,id,app_id,installation_id)
);
CREATE INDEX github_installation_routes_lookup ON linex.github_installation_routes (app_id,installation_id,organization_id,connection_id);

CREATE TABLE linex.github_lifecycle_deliveries (
    organization_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    delivery_id text NOT NULL CHECK (octet_length(delivery_id) = 36 AND delivery_id ~ '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'),
    payload_hash bytea NOT NULL CHECK (octet_length(payload_hash) = 32),
    change_kind text NOT NULL CHECK (change_kind IN ('removed','suspended','verification_required','repositories_removed','selection_invalid')),
    observed_at timestamptz NOT NULL,
    PRIMARY KEY (organization_id,connection_id,delivery_id),
    FOREIGN KEY (organization_id,connection_id) REFERENCES linex.github_connections(organization_id,id)
);

CREATE TABLE linex.github_lifecycle_repository_removals (
    organization_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    delivery_id text NOT NULL,
    repository_id bigint NOT NULL CHECK (repository_id > 0),
    PRIMARY KEY (organization_id,connection_id,delivery_id,repository_id),
    FOREIGN KEY (organization_id,connection_id,delivery_id) REFERENCES linex.github_lifecycle_deliveries(organization_id,connection_id,delivery_id)
);

ALTER TABLE linex.audit_events ALTER COLUMN actor_user_id DROP NOT NULL;
ALTER TABLE linex.audit_events ADD COLUMN actor_system text;
ALTER TABLE linex.audit_events DROP CONSTRAINT audit_events_actor_known;
ALTER TABLE linex.audit_events ADD CONSTRAINT audit_events_actor_known CHECK (
    (actor_type = 'authenticated_user' AND actor_user_id IS NOT NULL AND actor_system IS NULL)
    OR (actor_type = 'system' AND actor_user_id IS NULL AND actor_system IS NOT NULL AND actor_system = 'manager')
);

-- Exact connection policies; no new helper or stored business routine.
ALTER TABLE linex.github_connections ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_connections FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_connection_operations ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_connection_operations FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_repositories ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_repositories FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_repository_selections ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_repository_selections FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_connection_observations ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_connection_observations FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_permission_observations ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_permission_observations FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_connection_idempotency ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_connection_idempotency FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_installation_routes ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_installation_routes FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_installation_budgets ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_installation_budgets FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_app_user_budgets ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_app_user_budgets FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_lifecycle_deliveries ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_lifecycle_deliveries FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_lifecycle_repository_removals ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_lifecycle_repository_removals FORCE ROW LEVEL SECURITY;
CREATE POLICY github_connections_owner ON linex.github_connections TO linex_runtime USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id)))) WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY github_connection_operations_owner ON linex.github_connection_operations TO linex_runtime USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id)))) WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY github_repositories_owner ON linex.github_repositories TO linex_runtime USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id)))) WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY github_repository_selections_owner ON linex.github_repository_selections TO linex_runtime USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id)))) WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY github_connection_observations_owner ON linex.github_connection_observations TO linex_runtime USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id)))) WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY github_permission_observations_owner ON linex.github_permission_observations TO linex_runtime USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id)))) WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY github_connection_idempotency_owner ON linex.github_connection_idempotency TO linex_runtime USING (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))) AND actor_user_id = COALESCE(linex.context_user_id(), linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)))) WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))) AND actor_user_id = COALESCE(linex.context_user_id(), linex.try_uuid_v7(current_setting('linex.platform_admin_id', true))));
CREATE POLICY github_installation_routes_owner_insert ON linex.github_installation_routes FOR INSERT TO linex_runtime WITH CHECK (linex.can_access_organization(organization_id) AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active') AND ((current_setting('linex.context_mode', true) = 'platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)) AND u.lifecycle_state = 'active')) OR (current_setting('linex.context_mode', true) = 'tenant' AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY github_installation_budgets_connection ON linex.github_installation_budgets TO linex_runtime USING (current_setting('linex.context_mode', true) IN ('tenant','platform_organization') AND EXISTS (SELECT 1 FROM linex.github_connections c WHERE c.app_id = github_installation_budgets.app_id AND c.installation_id = github_installation_budgets.installation_id AND c.state = 'active' AND c.removed_at IS NULL)) WITH CHECK (current_setting('linex.context_mode', true) IN ('tenant','platform_organization') AND EXISTS (SELECT 1 FROM linex.github_connections c WHERE c.app_id = github_installation_budgets.app_id AND c.installation_id = github_installation_budgets.installation_id AND c.state = 'active' AND c.removed_at IS NULL));
CREATE POLICY github_app_user_budgets_actor ON linex.github_app_user_budgets TO linex_runtime USING (current_setting('linex.context_mode', true) IN ('tenant','platform_organization') AND EXISTS (SELECT 1 FROM linex.github_connection_operations o JOIN linex.github_connections c ON c.organization_id = o.organization_id AND c.id = o.connection_id WHERE c.app_id = github_app_user_budgets.app_id AND o.github_user_id = github_app_user_budgets.github_user_id AND o.kind = 'authorize' AND o.actor_user_id = COALESCE(linex.context_user_id(), linex.try_uuid_v7(current_setting('linex.platform_admin_id', true))))) WITH CHECK (current_setting('linex.context_mode', true) IN ('tenant','platform_organization') AND EXISTS (SELECT 1 FROM linex.github_connection_operations o JOIN linex.github_connections c ON c.organization_id = o.organization_id AND c.id = o.connection_id WHERE c.app_id = github_app_user_budgets.app_id AND o.github_user_id = github_app_user_budgets.github_user_id AND o.kind = 'authorize' AND o.actor_user_id = COALESCE(linex.context_user_id(), linex.try_uuid_v7(current_setting('linex.platform_admin_id', true)))));
CREATE POLICY github_installation_routes_verified ON linex.github_installation_routes FOR SELECT TO linex_runtime USING (current_setting('linex.context_mode', true) = 'github_installation_route' AND current_setting('linex.organization_id', true) = '' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = '' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND app_id::text = current_setting('linex.github_app_id', true) AND installation_id::text = current_setting('linex.github_installation_id', true));
CREATE POLICY github_installation_routes_lifecycle ON linex.github_installation_routes FOR SELECT TO linex_runtime USING (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND connection_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND app_id::text = current_setting('linex.github_app_id', true) AND installation_id::text = current_setting('linex.github_installation_id', true));
CREATE POLICY organizations_github_lifecycle_read ON linex.organizations FOR SELECT TO linex_runtime USING (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = organizations.id AND r.connection_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true)));
CREATE POLICY organizations_github_lifecycle_lock ON linex.organizations FOR UPDATE TO linex_runtime USING (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = organizations.id AND r.connection_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true))) WITH CHECK (false);
CREATE POLICY github_connections_system_read ON linex.github_connections FOR SELECT TO linex_runtime USING (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = github_connections.organization_id AND r.connection_id = github_connections.id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true)));
CREATE POLICY github_connections_system_invalidate ON linex.github_connections FOR UPDATE TO linex_runtime USING (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = github_connections.organization_id AND r.connection_id = github_connections.id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true))) WITH CHECK (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = github_connections.organization_id AND r.connection_id = github_connections.id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true)) AND state IN ('invalid','removed'));
CREATE POLICY github_connection_operations_system_read ON linex.github_connection_operations FOR SELECT TO linex_runtime USING (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND connection_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = github_connection_operations.organization_id AND r.connection_id = github_connection_operations.connection_id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true)));
CREATE POLICY github_connection_operations_system_invalidate ON linex.github_connection_operations FOR UPDATE TO linex_runtime USING (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND connection_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = github_connection_operations.organization_id AND r.connection_id = github_connection_operations.connection_id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true))) WITH CHECK (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND connection_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = github_connection_operations.organization_id AND r.connection_id = github_connection_operations.connection_id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true)) AND state IN ('failed','canceled'));
CREATE POLICY github_repositories_system_read ON linex.github_repositories FOR SELECT TO linex_runtime USING (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND connection_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = github_repositories.organization_id AND r.connection_id = github_repositories.connection_id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true)));
CREATE POLICY github_repositories_system_invalidate ON linex.github_repositories FOR UPDATE TO linex_runtime USING (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND connection_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = github_repositories.organization_id AND r.connection_id = github_repositories.connection_id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true))) WITH CHECK (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND connection_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = github_repositories.organization_id AND r.connection_id = github_repositories.connection_id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true)) AND invalidated_at IS NOT NULL);
CREATE POLICY github_lifecycle_deliveries_system ON linex.github_lifecycle_deliveries TO linex_runtime USING (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND connection_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = github_lifecycle_deliveries.organization_id AND r.connection_id = github_lifecycle_deliveries.connection_id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true))) WITH CHECK (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND connection_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = github_lifecycle_deliveries.organization_id AND r.connection_id = github_lifecycle_deliveries.connection_id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true)));
CREATE POLICY github_lifecycle_repository_removals_system ON linex.github_lifecycle_repository_removals TO linex_runtime USING (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND connection_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = github_lifecycle_repository_removals.organization_id AND r.connection_id = github_lifecycle_repository_removals.connection_id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true))) WITH CHECK (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND connection_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = github_lifecycle_repository_removals.organization_id AND r.connection_id = github_lifecycle_repository_removals.connection_id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true)));
CREATE POLICY audit_github_system_insert ON linex.audit_events FOR INSERT TO linex_runtime WITH CHECK (current_setting('linex.context_mode', true) = 'github_lifecycle_tenant' AND current_setting('linex.user_id', true) = '' AND current_setting('linex.system_actor', true) = 'manager' AND current_setting('linex.platform_admin_id', true) = '' AND current_setting('linex.bootstrap_operation', true) = '' AND current_setting('linex.eligible_email', true) = '' AND linex.try_uuid_v7(current_setting('linex.organization_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) IS NOT NULL AND linex.try_uuid_v7(current_setting('linex.correlation_id', true)) IS NOT NULL AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id', true)) AND target_id = linex.try_uuid_v7(current_setting('linex.github_connection_id', true)) AND EXISTS (SELECT 1 FROM linex.github_installation_routes r WHERE r.organization_id = audit_events.organization_id AND r.connection_id = audit_events.target_id AND r.app_id::text = current_setting('linex.github_app_id', true) AND r.installation_id::text = current_setting('linex.github_installation_id', true)) AND actor_type = 'system' AND actor_user_id IS NULL AND actor_system = 'manager' AND effective_scope = 'organization' AND action = 'github.connection.lifecycle' AND target_type = 'provider_connection' AND EXISTS (SELECT 1 FROM linex.github_connections c WHERE c.organization_id = audit_events.organization_id AND c.id = audit_events.target_id));
REVOKE ALL ON linex.github_connections, linex.github_connection_operations, linex.github_repositories, linex.github_repository_selections, linex.github_connection_observations, linex.github_permission_observations, linex.github_connection_idempotency, linex.github_installation_routes, linex.github_installation_budgets, linex.github_app_user_budgets, linex.github_lifecycle_deliveries, linex.github_lifecycle_repository_removals FROM PUBLIC;
GRANT SELECT, INSERT ON linex.github_connections, linex.github_connection_operations, linex.github_repositories, linex.github_repository_selections, linex.github_connection_observations, linex.github_permission_observations, linex.github_connection_idempotency, linex.github_installation_routes, linex.github_installation_budgets, linex.github_app_user_budgets, linex.github_lifecycle_deliveries, linex.github_lifecycle_repository_removals TO linex_runtime;
GRANT UPDATE (state,revision,generation,check_sequence,account_id,account_name,verified_at,removed_at) ON linex.github_connections TO linex_runtime;
GRANT UPDATE (state,health,fence,attempts,lease_until,retry_at,finished_at,algorithm,key_version,nonce,ciphertext) ON linex.github_connection_operations TO linex_runtime;
GRANT UPDATE (display_name,default_branch,archived,disabled,health,verified_operation_id,latest_operation_id,checked_at,invalidated_at) ON linex.github_repositories TO linex_runtime;
GRANT UPDATE (remaining,resets_at,blocked_until,generation) ON linex.github_installation_budgets TO linex_runtime;
GRANT UPDATE (remaining,resets_at,blocked_until,generation) ON linex.github_app_user_budgets TO linex_runtime;
GRANT DELETE ON linex.github_connection_idempotency TO linex_runtime;
