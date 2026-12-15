CREATE TABLE linex.organization_secrets (
    organization_id uuid NOT NULL REFERENCES linex.organizations(id),
    id uuid NOT NULL CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    kind text NOT NULL CHECK (kind IN ('oci_registry', 'agent_environment')),
    display_name text NOT NULL CHECK (octet_length(display_name) BETWEEN 1 AND 160),
    revision bigint NOT NULL CHECK (revision > 0),
    current_version_id uuid,
    created_at timestamptz NOT NULL,
    removed_at timestamptz,
    PRIMARY KEY (organization_id, id),
    UNIQUE (organization_id, id, kind)
);

CREATE TABLE linex.secret_value_versions (
    organization_id uuid NOT NULL,
    secret_id uuid NOT NULL,
    id uuid NOT NULL CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    kind text NOT NULL,
    number bigint NOT NULL CHECK (number > 0),
    author_user_id uuid NOT NULL REFERENCES linex.users(id),
    created_at timestamptz NOT NULL,
    revoked_at timestamptz,
    PRIMARY KEY (organization_id, secret_id, id),
    UNIQUE (organization_id, secret_id, id, kind),
    UNIQUE (organization_id, secret_id, number),
    FOREIGN KEY (organization_id, secret_id, kind)
        REFERENCES linex.organization_secrets(organization_id, id, kind)
);
CREATE INDEX secret_value_versions_author ON linex.secret_value_versions(author_user_id);
CREATE INDEX secret_value_versions_kind ON linex.secret_value_versions(organization_id, secret_id, kind);
ALTER TABLE linex.organization_secrets ADD CONSTRAINT organization_secrets_current_version
    FOREIGN KEY (organization_id, id, current_version_id, kind)
    REFERENCES linex.secret_value_versions(organization_id, secret_id, id, kind);
CREATE INDEX organization_secrets_current_version ON linex.organization_secrets(organization_id, id, current_version_id, kind);

CREATE TABLE linex.secret_value_envelopes (
    organization_id uuid NOT NULL,
    secret_id uuid NOT NULL,
    version_id uuid NOT NULL,
    kind text NOT NULL,
    algorithm text NOT NULL CHECK (algorithm = 'AES-256-GCM'),
    key_version text NOT NULL REFERENCES linex.credential_key_references(key_version),
    nonce bytea NOT NULL CHECK (octet_length(nonce) = 12),
    ciphertext bytea NOT NULL CHECK (octet_length(ciphertext) BETWEEN 17 AND 65552),
    PRIMARY KEY (organization_id, secret_id, version_id),
    UNIQUE (key_version, nonce),
    FOREIGN KEY (organization_id, secret_id, version_id, kind)
        REFERENCES linex.secret_value_versions(organization_id, secret_id, id, kind)
);
CREATE INDEX secret_value_envelopes_rotation ON linex.secret_value_envelopes(key_version, organization_id, version_id);
CREATE INDEX secret_value_envelopes_version ON linex.secret_value_envelopes(organization_id, secret_id, version_id, kind);

CREATE TABLE linex.project_secret_grants (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    id uuid NOT NULL CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    secret_id uuid NOT NULL,
    kind text NOT NULL,
    grant_generation bigint NOT NULL CHECK (grant_generation > 0),
    registry_hostname text,
    namespace_prefix text,
    environment_stages text[] NOT NULL,
    author_user_id uuid NOT NULL REFERENCES linex.users(id),
    created_at timestamptz NOT NULL,
    revoked_at timestamptz,
    PRIMARY KEY (organization_id, project_id, id),
    UNIQUE (organization_id, project_id, id, secret_id),
    FOREIGN KEY (project_id, organization_id) REFERENCES linex.projects(id, organization_id),
    FOREIGN KEY (organization_id, secret_id, kind)
        REFERENCES linex.organization_secrets(organization_id, id, kind),
    CHECK (
        (kind = 'oci_registry' AND registry_hostname IS NOT NULL AND namespace_prefix IS NOT NULL
            AND octet_length(registry_hostname) BETWEEN 1 AND 253
            AND octet_length(namespace_prefix) BETWEEN 1 AND 255 AND cardinality(environment_stages) = 0)
        OR (kind = 'agent_environment' AND registry_hostname IS NULL AND namespace_prefix IS NULL
            AND cardinality(environment_stages) <= 5 AND array_position(environment_stages, NULL) IS NULL
            AND environment_stages <@ ARRAY['bootstrap','codex','app_start','validation','app_stop']::text[])
    )
);
CREATE INDEX project_secret_grants_secret ON linex.project_secret_grants(organization_id, secret_id, kind);
CREATE INDEX project_secret_grants_author ON linex.project_secret_grants(author_user_id);
CREATE INDEX project_secret_grants_project ON linex.project_secret_grants(project_id, organization_id);

CREATE TABLE linex.settings_secret_references (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    settings_id uuid NOT NULL,
    binding_number smallint NOT NULL CHECK (binding_number BETWEEN 1 AND 100),
    grant_id uuid NOT NULL,
    secret_id uuid NOT NULL,
    version_id uuid NOT NULL,
    environment_name text,
    stages text[] NOT NULL,
    PRIMARY KEY (organization_id, project_id, settings_id, binding_number),
    FOREIGN KEY (organization_id, project_id, settings_id)
        REFERENCES linex.project_settings_revisions(organization_id, project_id, id),
    FOREIGN KEY (organization_id, project_id, grant_id, secret_id)
        REFERENCES linex.project_secret_grants(organization_id, project_id, id, secret_id),
    FOREIGN KEY (organization_id, secret_id, version_id)
        REFERENCES linex.secret_value_versions(organization_id, secret_id, id),
    CHECK (environment_name ~ '^[A-Za-z_][A-Za-z0-9_]{0,127}$' OR environment_name IS NULL),
    CHECK (environment_name IS NOT NULL OR cardinality(stages) = 0),
    CHECK (cardinality(stages) <= 5 AND array_position(stages, NULL) IS NULL
        AND stages <@ ARRAY['bootstrap','codex','app_start','validation','app_stop']::text[])
);
CREATE INDEX settings_secret_references_grant ON linex.settings_secret_references(organization_id, project_id, grant_id, secret_id);
CREATE INDEX settings_secret_references_version ON linex.settings_secret_references(organization_id, secret_id, version_id);

ALTER TABLE linex.executions ADD CONSTRAINT executions_secret_settings_key
    UNIQUE (organization_id, project_id, id, settings_revision_id);

CREATE TABLE linex.execution_secret_pins (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    execution_id uuid NOT NULL,
    settings_id uuid NOT NULL,
    binding_number smallint NOT NULL,
    PRIMARY KEY (organization_id, project_id, execution_id, settings_id, binding_number),
    FOREIGN KEY (organization_id, project_id, execution_id, settings_id)
        REFERENCES linex.executions(organization_id, project_id, id, settings_revision_id),
    FOREIGN KEY (organization_id, project_id, settings_id, binding_number)
        REFERENCES linex.settings_secret_references(organization_id, project_id, settings_id, binding_number)
);
CREATE INDEX execution_secret_pins_reference ON linex.execution_secret_pins(organization_id, project_id, settings_id, binding_number);

ALTER TABLE linex.organization_secrets ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.organization_secrets FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.secret_value_versions ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.secret_value_versions FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.secret_value_envelopes ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.secret_value_envelopes FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.project_secret_grants ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_secret_grants FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.settings_secret_references ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.settings_secret_references FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.execution_secret_pins ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.execution_secret_pins FORCE ROW LEVEL SECURITY;

GRANT SELECT, INSERT ON linex.organization_secrets, linex.secret_value_versions,
    linex.secret_value_envelopes, linex.project_secret_grants, linex.settings_secret_references,
    linex.execution_secret_pins TO linex_runtime;
GRANT UPDATE (revision, current_version_id, removed_at) ON linex.organization_secrets TO linex_runtime;
GRANT UPDATE (revoked_at) ON linex.secret_value_versions, linex.project_secret_grants TO linex_runtime;
GRANT UPDATE (key_version, nonce, ciphertext) ON linex.secret_value_envelopes TO linex_runtime;

CREATE POLICY project_secret_grants_read ON linex.project_secret_grants FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND (current_setting('linex.context_mode',true) = 'platform_organization'
        OR (current_setting('linex.context_mode',true) = 'tenant'
            AND (current_setting('linex.system_actor',true) = 'manager'
                OR (linex.context_user_is_active() AND (linex.current_user_is_owner(organization_id)
                    OR EXISTS (
                        SELECT 1 FROM linex.project_role_assignments a
                        JOIN linex.organization_memberships m
                            ON (m.organization_id,m.id) = (a.organization_id,a.organization_membership_id)
                        WHERE (a.organization_id,a.project_id) = (project_secret_grants.organization_id,project_secret_grants.project_id)
                            AND a.role IN ('operator','developer') AND m.user_id = linex.context_user_id()
                            AND a.project_available)))))));

CREATE POLICY project_secret_grants_manage ON linex.project_secret_grants TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND (current_setting('linex.context_mode',true) = 'platform_organization'
        OR (current_setting('linex.context_mode',true) = 'tenant'
            AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));

CREATE POLICY organization_secrets_manage ON linex.organization_secrets TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND (current_setting('linex.context_mode',true) = 'platform_organization'
        OR (current_setting('linex.context_mode',true) = 'tenant'
            AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));

CREATE POLICY organization_secrets_grant_read ON linex.organization_secrets FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode',true) = 'tenant'
        AND (current_setting('linex.system_actor',true) = 'manager'
        OR EXISTS (SELECT 1 FROM linex.project_secret_grants g
            WHERE (g.organization_id,g.secret_id) = (organization_secrets.organization_id,organization_secrets.id)
                AND g.project_id::text = current_setting('linex.project_configuration_id',true) AND g.revoked_at IS NULL)));

CREATE POLICY secret_value_versions_manage ON linex.secret_value_versions TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND (current_setting('linex.context_mode',true) = 'platform_organization'
        OR (current_setting('linex.context_mode',true) = 'tenant'
            AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));

CREATE POLICY secret_value_versions_grant_read ON linex.secret_value_versions FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode',true) = 'tenant'
        AND EXISTS (SELECT 1 FROM linex.organization_secrets s
            WHERE (s.organization_id,s.id) = (secret_value_versions.organization_id,secret_value_versions.secret_id)));

CREATE POLICY secret_value_envelopes_insert ON linex.secret_value_envelopes FOR INSERT TO linex_runtime
    WITH CHECK (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND (current_setting('linex.context_mode',true) = 'platform_organization'
        OR (current_setting('linex.context_mode',true) = 'tenant'
            AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id)))
        AND EXISTS (SELECT 1 FROM linex.credential_key_write_gate gate
            WHERE gate.singleton AND (gate.key_version IS NULL OR gate.key_version = secret_value_envelopes.key_version)));

CREATE POLICY secret_value_envelopes_rotation_read ON linex.secret_value_envelopes FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode',true) = 'platform_organization'
        AND current_setting('linex.credential_rotation',true) = 'on');

CREATE POLICY secret_value_envelopes_rotation_write ON linex.secret_value_envelopes FOR UPDATE TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode',true) = 'platform_organization'
        AND current_setting('linex.credential_rotation',true) = 'on');

CREATE POLICY settings_secret_references_configuration ON linex.settings_secret_references TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND EXISTS (SELECT 1 FROM linex.project_settings_revisions r
            WHERE (r.organization_id,r.project_id,r.id) = (settings_secret_references.organization_id,settings_secret_references.project_id,settings_secret_references.settings_id)));

CREATE POLICY settings_secret_references_manager ON linex.settings_secret_references FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode',true) = 'tenant'
        AND current_setting('linex.system_actor',true) = 'manager');

CREATE POLICY execution_secret_pins_manager ON linex.execution_secret_pins TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode',true) = 'tenant'
        AND current_setting('linex.system_actor',true) = 'manager');

-- Carry only the reference count and generation into workflow RLS. Existing
-- configuration history may contain unresolved IDs from the M3.5 contract.
CREATE TABLE linex.settings_secret_context (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    settings_id uuid NOT NULL,
    grant_generation bigint NOT NULL CHECK (grant_generation > 0),
    settings_number bigint NOT NULL CHECK (settings_number > 0),
    reference_count smallint NOT NULL CHECK (reference_count BETWEEN 0 AND 100),
    PRIMARY KEY (organization_id, project_id, settings_id),
    FOREIGN KEY (organization_id, project_id, settings_id)
        REFERENCES linex.project_settings_revisions(organization_id, project_id, id)
);
CREATE UNIQUE INDEX settings_secret_context_number ON linex.settings_secret_context(organization_id, project_id, settings_number);
ALTER TABLE linex.project_settings_revisions NO FORCE ROW LEVEL SECURITY;
INSERT INTO linex.settings_secret_context
    SELECT organization_id, project_id, id, grant_generation, number, jsonb_array_length(requested->'secrets')
    FROM linex.project_settings_revisions;
ALTER TABLE linex.project_settings_revisions FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.settings_secret_context ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.settings_secret_context FORCE ROW LEVEL SECURITY;
GRANT SELECT, INSERT ON linex.settings_secret_context TO linex_runtime;

CREATE POLICY settings_secret_context_configuration ON linex.settings_secret_context TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND EXISTS (SELECT 1 FROM linex.project_settings_revisions r
            WHERE (r.organization_id,r.project_id,r.id) = (settings_secret_context.organization_id,settings_secret_context.project_id,settings_secret_context.settings_id)));

CREATE POLICY settings_secret_context_manager ON linex.settings_secret_context FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode',true) = 'tenant'
        AND current_setting('linex.system_actor',true) = 'manager');

CREATE POLICY execution_secret_pins_authorized_insert ON linex.execution_secret_pins FOR INSERT TO linex_runtime
    WITH CHECK (linex.context_is_valid() AND organization_id=linex.context_organization_id()
        AND EXISTS (SELECT 1 FROM linex.executions e
            WHERE (e.organization_id,e.project_id,e.id,e.settings_revision_id) =
                (execution_secret_pins.organization_id,execution_secret_pins.project_id,execution_secret_pins.execution_id,execution_secret_pins.settings_id))
        AND (current_setting('linex.context_mode',true)='platform_organization'
        OR (current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active()
            AND (linex.current_user_is_owner(organization_id) OR EXISTS (
                SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m
                    ON (m.organization_id,m.id)=(a.organization_id,a.organization_membership_id)
                WHERE (a.organization_id,a.project_id)=(execution_secret_pins.organization_id,execution_secret_pins.project_id)
                    AND a.role IN ('operator','developer') AND a.project_available AND m.user_id=linex.context_user_id()
            )))));

CREATE POLICY secret_value_envelopes_execution ON linex.secret_value_envelopes FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND organization_id=linex.context_organization_id()
        AND current_setting('linex.context_mode',true)='tenant'
        AND current_setting('linex.system_actor',true)='manager'
        AND EXISTS (SELECT 1 FROM linex.execution_secret_pins pin
            JOIN linex.settings_secret_references r USING (organization_id,project_id,settings_id,binding_number)
            WHERE (r.organization_id,r.secret_id,r.version_id) =
                (secret_value_envelopes.organization_id,secret_value_envelopes.secret_id,secret_value_envelopes.version_id)
                AND pin.project_id::text=current_setting('linex.workflow_project',true)
                AND pin.execution_id::text=current_setting('linex.secret_use_execution',true)));

CREATE POLICY audit_secret_execution_use ON linex.audit_events FOR INSERT TO linex_runtime
    WITH CHECK (linex.context_is_valid() AND organization_id=linex.context_organization_id()
        AND current_setting('linex.context_mode',true)='tenant' AND current_setting('linex.system_actor',true)='manager'
        AND actor_type='system' AND actor_system='manager' AND actor_user_id IS NULL
        AND target_type='organization' AND project_id IS NULL AND target_id=organization_id AND effective_scope='organization'
        AND action IN ('secret.use_admitted','secret.use_denied')
        AND after_state->>'execution_id'=current_setting('linex.secret_use_execution',true)
        AND after_state->>'project_id'=current_setting('linex.workflow_project',true));
