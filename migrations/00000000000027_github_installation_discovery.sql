-- ADR-0039. Catalogs remain private to the initiating actor and grant no repository access.
CREATE TABLE linex.github_installation_discoveries (
    id uuid PRIMARY KEY CHECK (pg_catalog.uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL REFERENCES linex.organizations(id) ON DELETE CASCADE,
    actor_user_id uuid NOT NULL REFERENCES linex.users(id) ON DELETE CASCADE,
    github_user_id bigint NOT NULL CHECK (github_user_id > 0),
    app_id bigint NOT NULL CHECK (app_id > 0),
    administrative boolean NOT NULL,
    state text NOT NULL CHECK (state IN ('pending', 'running', 'succeeded', 'failed')),
    health text NOT NULL CHECK (health IN (
        'unchecked', 'ready', 'denied', 'missing', 'rate_limited', 'unavailable',
        'invalid_response', 'verification_required', 'forbidden'
    )),
    fence bigint NOT NULL CHECK (fence >= 0),
    lease_until timestamptz,
    created_at timestamptz NOT NULL,
    expires_at timestamptz NOT NULL CHECK (
        expires_at > created_at AND expires_at <= created_at + interval '10 minutes'
    ),
    material_version uuid NOT NULL CONSTRAINT github_discoveries_material UNIQUE CHECK (
        pg_catalog.uuid_extract_version(material_version) IS NOT DISTINCT FROM 7::smallint
    ),
    state_hash bytea,
    browser_binding_hash bytea,
    algorithm text,
    key_version text REFERENCES linex.credential_key_references(key_version),
    nonce bytea,
    ciphertext bytea,
    key_hash bytea NOT NULL CHECK (octet_length(key_hash) = 32),
    fingerprint bytea NOT NULL CHECK (octet_length(fingerprint) = 32),
    CONSTRAINT github_discoveries_org_id UNIQUE (organization_id, id),
    CONSTRAINT github_discoveries_replay UNIQUE (organization_id, actor_user_id, administrative, key_hash),
    CHECK ((state = 'running') = (lease_until IS NOT NULL)),
    CHECK (
        (state = 'pending' AND fence = 0 AND
         state_hash IS NOT NULL AND octet_length(state_hash) = 32
         AND browser_binding_hash IS NOT NULL AND octet_length(browser_binding_hash) = 32
         AND algorithm IS NOT NULL AND algorithm = 'AES-256-GCM' AND key_version IS NOT NULL
         AND nonce IS NOT NULL AND octet_length(nonce) = 12
         AND ciphertext IS NOT NULL AND octet_length(ciphertext) = 146)
        OR
        (state <> 'pending' AND fence > 0 AND state_hash IS NULL AND browser_binding_hash IS NULL
         AND algorithm IS NULL AND key_version IS NULL AND nonce IS NULL AND ciphertext IS NULL)
    )
);

CREATE INDEX github_installation_discoveries_actor ON linex.github_installation_discoveries (actor_user_id);
CREATE INDEX github_installation_discoveries_actor_expiry
    ON linex.github_installation_discoveries (organization_id, actor_user_id, expires_at);
CREATE INDEX github_installation_discoveries_rotation
    ON linex.github_installation_discoveries (key_version, organization_id, id)
    WHERE key_version IS NOT NULL;

CREATE TABLE linex.github_installation_candidates (
    organization_id uuid NOT NULL,
    discovery_id uuid NOT NULL,
    installation_id bigint NOT NULL CHECK (installation_id > 0),
    account_name text NOT NULL CHECK (
        octet_length(account_name) BETWEEN 1 AND 128
        AND account_name !~ '[[:cntrl:]]'
    ),
    PRIMARY KEY (organization_id, discovery_id, installation_id),
    FOREIGN KEY (organization_id, discovery_id)
        REFERENCES linex.github_installation_discoveries (organization_id, id) ON DELETE CASCADE
);

ALTER TABLE linex.github_installation_discoveries ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_installation_discoveries FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_installation_candidates ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.github_installation_candidates FORCE ROW LEVEL SECURITY;

CREATE POLICY github_installation_discoveries_actor ON linex.github_installation_discoveries TO linex_runtime
    USING (
        current_setting('linex.credential_rotation', true) IS DISTINCT FROM 'on'
        AND linex.can_access_organization(organization_id)
        AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id = organization_id AND o.lifecycle_state = 'active')
        AND (
            (NOT administrative AND current_setting('linex.context_mode', true) = 'tenant'
                AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id)
                AND actor_user_id = linex.context_user_id())
            OR
            (administrative AND current_setting('linex.context_mode', true) = 'platform_organization'
                AND actor_user_id = linex.try_uuid_v7(current_setting('linex.platform_admin_id', true))
                AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id = actor_user_id AND u.lifecycle_state = 'active'))
        )
    );

CREATE POLICY github_installation_discoveries_expired ON linex.github_installation_discoveries
    AS RESTRICTIVE FOR DELETE TO linex_runtime USING (expires_at <= clock_timestamp());

CREATE POLICY github_installation_candidates_discovery_actor ON linex.github_installation_candidates TO linex_runtime
    USING (current_setting('linex.credential_rotation', true) IS DISTINCT FROM 'on' AND EXISTS (
        SELECT 1 FROM linex.github_installation_discoveries d
        WHERE d.organization_id = github_installation_candidates.organization_id
          AND d.id = github_installation_candidates.discovery_id
          AND d.expires_at > clock_timestamp()
    ));

CREATE POLICY github_app_user_budgets_discovery_actor ON linex.github_app_user_budgets TO linex_runtime
    USING (
        current_setting('linex.context_mode', true) IN ('tenant', 'platform_organization')
        AND current_setting('linex.credential_rotation', true) IS DISTINCT FROM 'on'
        AND EXISTS (
            SELECT 1 FROM linex.github_installation_discoveries d
            WHERE d.app_id = github_app_user_budgets.app_id
              AND d.github_user_id = github_app_user_budgets.github_user_id
              AND d.state IN ('pending', 'running') AND d.expires_at > clock_timestamp()
        )
    );

CREATE POLICY github_installation_discoveries_rotation_read ON linex.github_installation_discoveries FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on'
        AND organization_id = linex.context_organization_id() AND key_version IS NOT NULL);
CREATE POLICY github_installation_discoveries_rotation_update ON linex.github_installation_discoveries FOR UPDATE TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on'
        AND organization_id = linex.context_organization_id() AND key_version IS NOT NULL);

CREATE POLICY github_installation_discoveries_writer ON linex.github_installation_discoveries AS RESTRICTIVE FOR INSERT TO linex_runtime
    WITH CHECK (key_version IS NULL OR EXISTS (
        SELECT 1 FROM linex.credential_key_write_gate AS gate
        WHERE gate.singleton AND (gate.key_version IS NULL OR gate.key_version = github_installation_discoveries.key_version)
    ));
CREATE POLICY github_installation_discoveries_writer_update ON linex.github_installation_discoveries AS RESTRICTIVE FOR UPDATE TO linex_runtime
    USING (true)
    WITH CHECK (key_version IS NULL OR EXISTS (
        SELECT 1 FROM linex.credential_key_write_gate AS gate
        WHERE gate.singleton AND (gate.key_version IS NULL OR gate.key_version = github_installation_discoveries.key_version)
    ));

REVOKE ALL ON linex.github_installation_discoveries, linex.github_installation_candidates FROM PUBLIC;
GRANT SELECT, INSERT, DELETE ON linex.github_installation_discoveries TO linex_runtime;
GRANT UPDATE (state,health,fence,lease_until,state_hash,browser_binding_hash,algorithm,key_version,nonce,ciphertext)
    ON linex.github_installation_discoveries TO linex_runtime;
GRANT SELECT, INSERT ON linex.github_installation_candidates TO linex_runtime;
