-- M4.3 durable transition outputs. Claim and delivery are later packages.
CREATE TABLE linex.task_transition_intents (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    task_revision bigint NOT NULL,
    kind text NOT NULL CHECK (kind IN (
        'prepare_attempt','provision_worker','run_readiness','run_implementation','verify_and_publish',
        'cleanup_worker','verify_merge','merge_pull_request','plane_running','plane_feedback',
        'plane_review','plane_completed','plane_failed','plane_clear_transient','plane_clear_recovery_labels'
    )),
    available_at timestamptz NOT NULL,
    attempt_type text CHECK (attempt_type IN (
        'readiness','implementation','revision','retry','restart','check_repair','conflict_repair'
    )),
    settings_number bigint,
    branch_lineage_id uuid CHECK (uuid_extract_version(branch_lineage_id) IS NOT DISTINCT FROM 7::smallint OR branch_lineage_id IS NULL),
    superseded_lineage_id uuid CHECK (uuid_extract_version(superseded_lineage_id) IS NOT DISTINCT FROM 7::smallint OR superseded_lineage_id IS NULL),
    execution_id uuid,
    UNIQUE (organization_id,project_id,task_id,task_revision,kind),
    FOREIGN KEY (organization_id,project_id,task_id,task_revision)
        REFERENCES linex.task_events(organization_id,project_id,task_id,revision),
    FOREIGN KEY (organization_id,project_id,settings_number)
        REFERENCES linex.project_settings_revisions(organization_id,project_id,number),
    FOREIGN KEY (organization_id,project_id,task_id,execution_id)
        REFERENCES linex.executions(organization_id,project_id,task_id,id),
    CHECK ((kind='prepare_attempt') = (attempt_type IS NOT NULL)),
    CHECK ((kind='prepare_attempt') = (settings_number IS NOT NULL)),
    CHECK ((kind='prepare_attempt') = (branch_lineage_id IS NOT NULL)),
    CHECK (superseded_lineage_id IS NULL OR
        (attempt_type IS NOT DISTINCT FROM 'restart' AND superseded_lineage_id<>branch_lineage_id))
);

CREATE INDEX task_transition_intents_settings ON linex.task_transition_intents
    (organization_id, project_id, settings_number) WHERE settings_number IS NOT NULL;
CREATE INDEX task_transition_intents_execution ON linex.task_transition_intents
    (organization_id, project_id, task_id, execution_id) WHERE execution_id IS NOT NULL;

ALTER TABLE linex.task_transition_intents ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.task_transition_intents FORCE ROW LEVEL SECURITY;
REVOKE ALL ON linex.task_transition_intents FROM PUBLIC;
GRANT SELECT,INSERT ON linex.task_transition_intents TO linex_runtime;

CREATE POLICY task_transition_intents_workflow ON linex.task_transition_intents
    TO linex_runtime USING (
        linex.context_is_valid() AND organization_id=linex.context_organization_id()
        AND EXISTS (
            SELECT 1 FROM linex.projects p
            WHERE p.id=task_transition_intents.project_id AND p.organization_id=task_transition_intents.organization_id
              AND p.ordinary_access AND (
                (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active'))
                OR (current_setting('linex.context_mode',true)='tenant'
                    AND EXISTS (
                        SELECT 1 FROM linex.organizations o
                        WHERE o.id=p.organization_id AND o.lifecycle_state='active'
                    )
                    AND (
                        current_setting('linex.system_actor',true)='manager'
                        OR (linex.context_user_is_active() AND (
                            linex.current_user_is_owner(p.organization_id)
                            OR EXISTS (
                                SELECT 1 FROM linex.project_role_assignments a
                                JOIN linex.organization_memberships m
                                  ON m.organization_id=a.organization_id AND m.id=a.organization_membership_id
                                WHERE a.organization_id=p.organization_id AND a.project_id=p.id
                                  AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')
                            )
                        ))
                    )
                )
              )
        )
    );

CREATE POLICY audit_workflow_manager_transition ON linex.audit_events
    FOR INSERT TO linex_runtime WITH CHECK (
        linex.context_is_valid()
        AND current_setting('linex.context_mode',true)='tenant'
        AND current_setting('linex.system_actor',true)='manager'
        AND organization_id=linex.context_organization_id()
        AND actor_type='system' AND actor_system='manager' AND actor_user_id IS NULL
        AND effective_scope='organization' AND target_type='project' AND target_id=project_id
        AND action='workflow.execution_append'
        AND EXISTS (
            SELECT 1 FROM linex.task_events e
            WHERE e.organization_id=audit_events.organization_id AND e.project_id=audit_events.project_id
              AND e.actor_user_id IS NULL AND e.correlation_id=audit_events.correlation_id
              AND e.id::text=audit_events.after_state->>'event_id'
        )
    );

-- Verified PR identity at a task revision. A restart reserves a different
-- lineage without rewriting prior Git observations.
CREATE TABLE linex.task_git_observations (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    task_revision bigint NOT NULL,
    branch_lineage_id uuid NOT NULL CHECK (uuid_extract_version(branch_lineage_id) IS NOT DISTINCT FROM 7::smallint),
    repository_id text NOT NULL CHECK (octet_length(repository_id) BETWEEN 1 AND 256),
    connection_id uuid NOT NULL,
    pull_request_number bigint NOT NULL CHECK (pull_request_number>0),
    head_sha text NOT NULL CHECK (head_sha ~ '^([0-9a-f]{40}|[0-9a-f]{64})$'),
    PRIMARY KEY (organization_id,project_id,task_id,task_revision),
    FOREIGN KEY (organization_id,project_id,task_id,task_revision)
        REFERENCES linex.task_events(organization_id,project_id,task_id,revision),
    FOREIGN KEY (organization_id,connection_id)
        REFERENCES linex.github_connections(organization_id,id)
);

CREATE INDEX task_git_observations_connection ON linex.task_git_observations (organization_id,connection_id);
ALTER TABLE linex.task_git_observations ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.task_git_observations FORCE ROW LEVEL SECURITY;
REVOKE ALL ON linex.task_git_observations FROM PUBLIC;
GRANT SELECT,INSERT ON linex.task_git_observations TO linex_runtime;

CREATE POLICY task_git_observations_workflow ON linex.task_git_observations
    TO linex_runtime USING (
        linex.context_is_valid() AND organization_id=linex.context_organization_id()
        AND EXISTS (
            SELECT 1 FROM linex.projects p
            WHERE p.id=task_git_observations.project_id AND p.organization_id=task_git_observations.organization_id
              AND p.ordinary_access AND (
                (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS
                    (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active'))
                OR (current_setting('linex.context_mode',true)='tenant'
                    AND EXISTS (
                        SELECT 1 FROM linex.organizations o
                        WHERE o.id=p.organization_id AND o.lifecycle_state='active'
                    )
                    AND (
                        current_setting('linex.system_actor',true)='manager'
                        OR (linex.context_user_is_active() AND (
                            linex.current_user_is_owner(p.organization_id)
                            OR EXISTS (
                                SELECT 1 FROM linex.project_role_assignments a
                                JOIN linex.organization_memberships m
                                  ON m.organization_id=a.organization_id AND m.id=a.organization_membership_id
                                WHERE a.organization_id=p.organization_id AND a.project_id=p.id
                                  AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')
                            )
                        ))
                    )
                )
              )
        )
    );

-- Exact project serialization for independently verified Manager observations.
CREATE POLICY projects_task_transition_lock ON linex.projects FOR UPDATE TO linex_runtime
    USING (
        linex.context_is_valid() AND organization_id=linex.context_organization_id()
        AND current_setting('linex.context_mode',true)='tenant'
        AND current_setting('linex.system_actor',true)='manager'
        AND id=linex.try_uuid_v7(current_setting('linex.workflow_project',true))
        AND ordinary_access
    ) WITH CHECK (false);

CREATE POLICY project_provider_mappings_task_transition_read ON linex.project_provider_mappings
    FOR SELECT TO linex_runtime USING (
        linex.context_is_valid() AND organization_id=linex.context_organization_id()
        AND current_setting('linex.context_mode',true)='tenant'
        AND current_setting('linex.system_actor',true)='manager'
        AND project_id=linex.try_uuid_v7(current_setting('linex.workflow_project',true))
        AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=project_id
                    AND p.organization_id=project_provider_mappings.organization_id AND p.ordinary_access)
    );

-- The matrix already grants task commands to a scoped Platform Administrator.
-- Preserve that evidence without attributing the command to a tenant role.
ALTER TABLE linex.task_commands DROP CONSTRAINT task_commands_authorization_basis_check;
ALTER TABLE linex.task_commands ADD CONSTRAINT task_commands_authorization_basis_check
    CHECK (authorization_basis IN ('owner','operator','developer','platform_admin','manager'));
