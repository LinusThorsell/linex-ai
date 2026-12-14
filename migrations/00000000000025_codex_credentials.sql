CREATE TABLE linex.codex_credential_versions (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL REFERENCES linex.organizations(id),
    author_user_id uuid NOT NULL REFERENCES linex.users(id),
    kind text NOT NULL CHECK (kind IN ('api_key', 'chatgpt')),
    created_at timestamptz NOT NULL,
    algorithm text NOT NULL CHECK (algorithm = 'AES-256-GCM'),
    key_version text NOT NULL REFERENCES linex.credential_key_references(key_version),
    nonce bytea NOT NULL CHECK (octet_length(nonce) = 12),
    ciphertext bytea NOT NULL CHECK (octet_length(ciphertext) BETWEEN 17 AND 262160),
    UNIQUE (organization_id, id, kind),
    UNIQUE (key_version, nonce)
);
CREATE INDEX codex_credential_versions_author ON linex.codex_credential_versions (author_user_id);
CREATE INDEX codex_credential_versions_rotation ON linex.codex_credential_versions (key_version, organization_id, id);

CREATE TABLE linex.codex_credential_heads (
    organization_id uuid PRIMARY KEY REFERENCES linex.organizations(id),
    revision bigint NOT NULL CHECK (revision > 0),
    active_version_id uuid,
    kind text,
    last_four text,
    masked_identity text,
    plan text,
    health text CHECK (health IN ('healthy', 'denied', 'rate_limited', 'unavailable', 'invalid_response')),
    checked_at timestamptz,
    FOREIGN KEY (organization_id, active_version_id, kind)
        REFERENCES linex.codex_credential_versions (organization_id, id, kind),
    CHECK (
        (active_version_id IS NULL AND kind IS NULL AND last_four IS NULL
            AND masked_identity IS NULL AND plan IS NULL AND health IS NULL AND checked_at IS NULL)
        OR
        (active_version_id IS NOT NULL AND kind IS NOT NULL AND health IS NOT NULL AND checked_at IS NOT NULL
            AND ((kind = 'api_key' AND last_four IS NOT NULL AND last_four ~ '^[!-~]{4}$'
                  AND masked_identity IS NULL AND plan IS NULL)
                OR (kind = 'chatgpt' AND last_four IS NULL AND masked_identity IS NOT NULL
                    AND octet_length(masked_identity) BETWEEN 4 AND 12
                    AND plan IS NOT NULL AND plan ~ '^[a-z_]{1,32}$')))
    )
);

CREATE TABLE linex.codex_device_attempts (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL REFERENCES linex.organizations(id),
    actor_user_id uuid NOT NULL REFERENCES linex.users(id),
    administrator boolean NOT NULL,
    expected_revision bigint NOT NULL CHECK (expected_revision > 0),
    idempotency_key_hash bytea NOT NULL CHECK (octet_length(idempotency_key_hash) = 32),
    request_fingerprint bytea NOT NULL CHECK (octet_length(request_fingerprint) = 32),
    lease_owner uuid NOT NULL CHECK (uuid_extract_version(lease_owner) IS NOT DISTINCT FROM 7::smallint),
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL CHECK (expires_at > created_at),
    lease_until timestamptz NOT NULL CHECK (lease_until > created_at AND lease_until <= expires_at),
    state text NOT NULL CHECK (state IN ('starting', 'awaiting_user', 'connected', 'failed', 'restart_required')),
    error_code text CHECK (error_code IN ('credential_unhealthy', 'provider_rate_limited',
        'service_unavailable', 'provider_invalid_response', 'revision_conflict', 'forbidden', 'restart_required')),
    finished_at timestamptz CHECK (finished_at >= created_at),
    algorithm text,
    key_version text REFERENCES linex.credential_key_references(key_version),
    nonce bytea,
    ciphertext bytea,
    active_version_id uuid,
    version_kind text NOT NULL CHECK (version_kind = 'chatgpt'),
    FOREIGN KEY (organization_id, active_version_id, version_kind)
        REFERENCES linex.codex_credential_versions (organization_id, id, kind),
    CHECK ((state IN ('connected', 'failed', 'restart_required')) = (finished_at IS NOT NULL)),
    CHECK ((state IN ('failed', 'restart_required')) = (error_code IS NOT NULL)),
    CHECK ((state = 'connected') = (active_version_id IS NOT NULL)),
    CHECK ((algorithm IS NULL) = (state <> 'awaiting_user')),
    CHECK ((key_version IS NULL) = (algorithm IS NULL)),
    CHECK ((nonce IS NULL) = (algorithm IS NULL)),
    CHECK ((ciphertext IS NULL) = (algorithm IS NULL)),
    CHECK (algorithm IS NULL OR (algorithm = 'AES-256-GCM'
        AND octet_length(nonce) = 12 AND octet_length(ciphertext) BETWEEN 17 AND 48)),
    UNIQUE (key_version, nonce)
);
CREATE INDEX codex_device_attempts_actor ON linex.codex_device_attempts (actor_user_id);
CREATE INDEX codex_device_attempts_latest ON linex.codex_device_attempts (organization_id, actor_user_id, administrator, created_at DESC, id DESC);
CREATE INDEX codex_device_attempts_version ON linex.codex_device_attempts (organization_id, active_version_id, version_kind)
    WHERE active_version_id IS NOT NULL;
CREATE INDEX codex_device_attempts_rotation ON linex.codex_device_attempts (key_version, organization_id, id)
    WHERE key_version IS NOT NULL;
CREATE UNIQUE INDEX codex_device_attempts_active ON linex.codex_device_attempts (organization_id, actor_user_id, administrator)
    WHERE state IN ('starting', 'awaiting_user');
CREATE INDEX codex_device_attempts_replay ON linex.codex_device_attempts
    (organization_id, actor_user_id, administrator, idempotency_key_hash, created_at DESC, id DESC);

ALTER TABLE linex.codex_credential_heads ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.codex_credential_heads FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.codex_credential_versions ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.codex_credential_versions FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.codex_device_attempts ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.codex_device_attempts FORCE ROW LEVEL SECURITY;

GRANT SELECT, INSERT ON linex.codex_credential_heads, linex.codex_credential_versions, linex.codex_device_attempts TO linex_runtime;
GRANT UPDATE (revision, active_version_id, kind, last_four, masked_identity, plan, health, checked_at)
    ON linex.codex_credential_heads TO linex_runtime;
GRANT UPDATE (key_version, nonce, ciphertext) ON linex.codex_credential_versions TO linex_runtime;
GRANT UPDATE (lease_until, state, error_code, finished_at, algorithm, key_version, nonce, ciphertext, active_version_id)
    ON linex.codex_device_attempts TO linex_runtime;

CREATE POLICY codex_heads_owner ON linex.codex_credential_heads TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND (current_setting('linex.context_mode', true) = 'platform_organization'
             OR (current_setting('linex.context_mode', true) = 'tenant'
                 AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY codex_heads_operator ON linex.codex_credential_heads FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'tenant'
        AND organization_id = linex.context_organization_id() AND linex.context_user_is_active()
        AND EXISTS (
            SELECT 1 FROM linex.project_role_assignments AS assignment
            JOIN linex.organization_memberships AS membership
                ON membership.id = assignment.organization_membership_id
                AND membership.organization_id = assignment.organization_id
            JOIN linex.projects AS project ON project.organization_id = assignment.organization_id
                AND project.id = assignment.project_id
            WHERE assignment.organization_id = codex_credential_heads.organization_id
                AND membership.user_id = linex.context_user_id()
                AND assignment.role = 'operator' AND project.lifecycle_state <> 'deleting'
        ));

CREATE POLICY codex_versions_owners_read ON linex.codex_credential_versions FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND (current_setting('linex.context_mode', true) = 'platform_organization'
             OR (current_setting('linex.context_mode', true) = 'tenant'
                 AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY codex_versions_owner_write ON linex.codex_credential_versions FOR INSERT TO linex_runtime
    WITH CHECK (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND ((current_setting('linex.context_mode', true) = 'platform_organization'
               AND author_user_id::text = current_setting('linex.platform_admin_id', true))
             OR (current_setting('linex.context_mode', true) = 'tenant'
                 AND author_user_id = linex.context_user_id() AND linex.context_user_is_active()
                 AND linex.current_user_is_owner(organization_id)))
        AND EXISTS (SELECT 1 FROM linex.credential_key_write_gate AS gate
            WHERE gate.singleton AND (gate.key_version IS NULL OR gate.key_version = codex_credential_versions.key_version)));
CREATE POLICY codex_versions_rotation ON linex.codex_credential_versions FOR UPDATE TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on' AND organization_id = linex.context_organization_id());

CREATE POLICY codex_attempts_actor ON linex.codex_device_attempts TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND ((administrator AND current_setting('linex.context_mode', true) = 'platform_organization'
                AND actor_user_id::text = current_setting('linex.platform_admin_id', true))
            OR (NOT administrator AND current_setting('linex.context_mode', true) = 'tenant'
                AND actor_user_id = linex.context_user_id() AND linex.context_user_is_active()
                AND linex.current_user_is_owner(organization_id))))
    WITH CHECK (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND ((administrator AND current_setting('linex.context_mode', true) = 'platform_organization'
                AND actor_user_id::text = current_setting('linex.platform_admin_id', true))
            OR (NOT administrator AND current_setting('linex.context_mode', true) = 'tenant'
                AND actor_user_id = linex.context_user_id() AND linex.context_user_is_active()
                AND linex.current_user_is_owner(organization_id))));
CREATE POLICY codex_attempts_rotation_read ON linex.codex_device_attempts FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on'
        AND organization_id = linex.context_organization_id() AND key_version IS NOT NULL);
CREATE POLICY codex_attempts_rotation_update ON linex.codex_device_attempts FOR UPDATE TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on'
        AND organization_id = linex.context_organization_id() AND key_version IS NOT NULL);

-- The original worker may discard its exact login after authority revocation.
-- This scope cannot insert, renew a pending lease, or activate a credential.
CREATE POLICY codex_attempts_cleanup_read ON linex.codex_device_attempts FOR SELECT TO linex_runtime
    USING (current_setting('linex.context_mode', true) = 'codex_device_cleanup'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND organization_id = linex.context_organization_id() AND actor_user_id = linex.context_user_id()
        AND id::text = current_setting('linex.codex_cleanup_attempt', true)
        AND lease_owner::text = current_setting('linex.codex_cleanup_owner', true));
CREATE POLICY codex_attempts_cleanup_update ON linex.codex_device_attempts FOR UPDATE TO linex_runtime
    USING (current_setting('linex.context_mode', true) = 'codex_device_cleanup'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND organization_id = linex.context_organization_id() AND actor_user_id = linex.context_user_id()
        AND id::text = current_setting('linex.codex_cleanup_attempt', true)
        AND lease_owner::text = current_setting('linex.codex_cleanup_owner', true)
        AND state IN ('starting', 'awaiting_user'))
    WITH CHECK (current_setting('linex.context_mode', true) = 'codex_device_cleanup'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND organization_id = linex.context_organization_id() AND actor_user_id = linex.context_user_id()
        AND id::text = current_setting('linex.codex_cleanup_attempt', true)
        AND lease_owner::text = current_setting('linex.codex_cleanup_owner', true)
        AND ((state = 'failed' AND error_code = 'forbidden')
             OR (state = 'restart_required' AND error_code = 'restart_required')));
CREATE POLICY audit_codex_attempt_cleanup ON linex.audit_events FOR INSERT TO linex_runtime
    WITH CHECK (current_setting('linex.context_mode', true) = 'codex_device_cleanup'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND organization_id = linex.context_organization_id() AND actor_user_id = linex.context_user_id()
        AND target_type = 'organization' AND target_id = organization_id
        AND EXISTS (
            SELECT 1 FROM linex.codex_device_attempts AS attempt
            WHERE attempt.id::text = current_setting('linex.codex_cleanup_attempt', true)
                AND attempt.lease_owner::text = current_setting('linex.codex_cleanup_owner', true)
                AND attempt.organization_id = audit_events.organization_id
                AND attempt.actor_user_id = audit_events.actor_user_id
                AND ((attempt.administrator AND effective_scope = 'platform_organization')
                    OR (NOT attempt.administrator AND effective_scope = 'organization'))
                AND ((attempt.state = 'failed' AND attempt.error_code = 'forbidden'
                        AND audit_events.action = 'codex_credential.device_forbidden')
                    OR (attempt.state = 'restart_required' AND attempt.error_code = 'restart_required'
                        AND audit_events.action = 'codex_credential.device_restart_required'))
        ));
