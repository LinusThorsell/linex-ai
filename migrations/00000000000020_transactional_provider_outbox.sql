-- M4.5. An effect's v1 identity is its immutable issuer ID.
ALTER TABLE linex.tasks ADD CONSTRAINT tasks_effect_plane_scope
    UNIQUE (organization_id,project_id,id,plane_connection_id,plane_workspace,plane_project_id);

CREATE TABLE linex.provider_effects (
    organization_id uuid NOT NULL,
    id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    task_revision bigint NOT NULL,
    kind text NOT NULL CHECK (kind IN (
        'merge_pull_request','plane_running','plane_feedback','plane_review','plane_completed',
        'plane_failed','plane_clear_transient','plane_clear_recovery_labels'
    )),
    payload_version integer NOT NULL CHECK (payload_version > 0),
    plane_connection_id uuid,
    plane_workspace text,
    plane_project_id text,
    git_observation_revision bigint CHECK (git_observation_revision <= task_revision),
    available_at timestamptz NOT NULL,
    disposition text NOT NULL CHECK (disposition IN (
        'pending','uncertain','succeeded','dead_letter','obsolete','deferred','discarded'
    )),
    fence bigint NOT NULL DEFAULT 0 CHECK (fence >= 0),
    attempts smallint NOT NULL DEFAULT 0 CHECK (attempts >= 0 AND attempts <= fence),
    lease_owner uuid CHECK (lease_owner IS NULL OR uuid_extract_version(lease_owner) IS NOT DISTINCT FROM 7::smallint),
    lease_until timestamptz,
    send_pending boolean NOT NULL DEFAULT false,
    reconciled boolean NOT NULL DEFAULT false,
    last_code text CHECK (last_code IN (
        'transient','rate_limited','forbidden','missing_scope','invalid_scope','permanent','unsupported',
        'unsupported_version','obsolete','uncertain','exhausted','released'
    )),
    comment_id text CHECK (octet_length(comment_id) BETWEEN 1 AND 256),
    action_id text CHECK (octet_length(action_id) BETWEEN 1 AND 256),
    PRIMARY KEY (organization_id,id),
    CONSTRAINT provider_effects_reconcile_scope UNIQUE (organization_id,project_id,plane_connection_id,plane_workspace,plane_project_id,id),
    FOREIGN KEY (organization_id,id,project_id,task_id,task_revision,kind)
        REFERENCES linex.task_transition_intents (organization_id,id,project_id,task_id,task_revision,kind),
    FOREIGN KEY (organization_id,project_id,task_id)
        REFERENCES linex.tasks (organization_id,project_id,id),
    FOREIGN KEY (organization_id,project_id,task_id,git_observation_revision)
        REFERENCES linex.task_git_observations (organization_id,project_id,task_id,task_revision),
    FOREIGN KEY (organization_id,project_id,task_id,plane_connection_id,plane_workspace,plane_project_id)
        REFERENCES linex.tasks (organization_id,project_id,id,plane_connection_id,plane_workspace,plane_project_id),
    CHECK ((kind='merge_pull_request' AND plane_connection_id IS NULL AND plane_workspace IS NULL AND plane_project_id IS NULL)
        OR (kind<>'merge_pull_request' AND plane_connection_id IS NOT NULL AND plane_workspace IS NOT NULL AND plane_project_id IS NOT NULL)),
    CHECK (git_observation_revision IS NULL OR kind='merge_pull_request'),
    CHECK (kind<>'merge_pull_request' OR git_observation_revision IS NOT NULL OR disposition='obsolete'),
    CHECK ((lease_owner IS NULL)=(lease_until IS NULL)),
    CHECK (lease_until IS NULL OR (fence>0 AND disposition IN ('pending','uncertain'))),
    CHECK (disposition <> 'uncertain' OR send_pending),
    CHECK (disposition <> 'succeeded' OR (comment_id IS NOT NULL AND NOT send_pending))
);
CREATE INDEX provider_effects_task ON linex.provider_effects
    (organization_id,project_id,task_id,task_revision);
CREATE INDEX provider_effects_git_observation ON linex.provider_effects
    (organization_id,project_id,task_id,git_observation_revision) WHERE git_observation_revision IS NOT NULL;

CREATE TABLE linex.provider_effect_attempts (
    organization_id uuid NOT NULL,
    effect_id uuid NOT NULL,
    fence bigint NOT NULL CHECK (fence>0),
    fact text NOT NULL CHECK (fact IN ('claim','send','receipt','finish','reconcile')),
    outcome text CHECK (outcome IN (
        'transient','rate_limited','forbidden','missing_scope','invalid_scope','permanent','unsupported',
        'unsupported_version','obsolete','uncertain','exhausted','released','confirmed'
    )),
    result_id text CHECK (octet_length(result_id) BETWEEN 1 AND 256),
    reset_at timestamptz,
    retry_after bigint CHECK (retry_after BETWEEN 0 AND 4294967295),
    recorded_at timestamptz NOT NULL,
    PRIMARY KEY (organization_id,effect_id,fence,fact),
    FOREIGN KEY (organization_id,effect_id) REFERENCES linex.provider_effects (organization_id,id),
    CHECK ((fact='finish') = (outcome IS NOT NULL)),
    CHECK (fact<>'receipt' OR result_id IS NOT NULL),
    CHECK (fact IN ('receipt','finish') OR result_id IS NULL),
    CHECK (fact='finish' OR (reset_at IS NULL AND retry_after IS NULL))
);

CREATE TABLE linex.provider_effect_dispatch (
    organization_id uuid NOT NULL,
    effect_id uuid NOT NULL,
    due_at timestamptz,
    PRIMARY KEY (organization_id,effect_id),
    FOREIGN KEY (organization_id,effect_id) REFERENCES linex.provider_effects (organization_id,id)
);
CREATE INDEX provider_effect_dispatch_due ON linex.provider_effect_dispatch (due_at,effect_id)
    WHERE due_at IS NOT NULL;

-- Backfill without deriving historical bindings from the current project map.
ALTER TABLE linex.task_transition_intents NO FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.tasks NO FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.task_events NO FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.task_commands NO FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.task_git_observations NO FORCE ROW LEVEL SECURITY;
INSERT INTO linex.provider_effects
    (organization_id,id,project_id,task_id,task_revision,kind,payload_version,git_observation_revision,
     plane_connection_id,plane_workspace,plane_project_id,available_at,disposition,last_code)
SELECT i.organization_id,i.id,i.project_id,i.task_id,i.task_revision,i.kind,1,pr.task_revision,
       CASE WHEN i.kind<>'merge_pull_request' THEN t.plane_connection_id END,
       CASE WHEN i.kind<>'merge_pull_request' THEN t.plane_workspace END,
       CASE WHEN i.kind<>'merge_pull_request' THEN t.plane_project_id END,
       i.available_at,
       CASE
         WHEN i.task_revision<>t.revision OR (i.kind='merge_pull_request' AND pr.task_revision IS NULL)
           THEN 'obsolete'
         WHEN i.kind='plane_completed' AND e.reason_code='merged' AND e.origin='github'
           AND t.lifecycle_state='completed' THEN 'pending'
         ELSE 'deferred'
       END,
       CASE WHEN i.task_revision<>t.revision OR (i.kind='merge_pull_request' AND pr.task_revision IS NULL)
            THEN 'obsolete' END
FROM linex.task_transition_intents i
JOIN linex.tasks t ON (t.organization_id,t.project_id,t.id)=(i.organization_id,i.project_id,i.task_id)
JOIN linex.task_events e ON (e.organization_id,e.project_id,e.task_id,e.revision)=
                           (i.organization_id,i.project_id,i.task_id,i.task_revision)
LEFT JOIN linex.task_commands c ON i.kind='merge_pull_request' AND c.kind='merge'
     AND (c.organization_id,c.project_id,c.task_id,c.id)=(e.organization_id,e.project_id,e.task_id,e.command_id)
LEFT JOIN LATERAL (
    SELECT g.task_revision FROM linex.task_git_observations g
    WHERE (g.organization_id,g.project_id,g.task_id)=(i.organization_id,i.project_id,i.task_id)
      AND g.task_revision<=i.task_revision
      AND g.branch_lineage_id=(
        SELECT a.branch_lineage_id FROM linex.task_transition_intents a
        WHERE (a.organization_id,a.project_id,a.task_id)=(i.organization_id,i.project_id,i.task_id)
          AND a.kind='prepare_attempt' AND a.task_revision<=i.task_revision
        ORDER BY a.task_revision DESC LIMIT 1
      )
    ORDER BY g.task_revision DESC LIMIT 1
) latest ON c.id IS NOT NULL
LEFT JOIN linex.task_git_observations pr ON (pr.organization_id,pr.project_id,pr.task_id,pr.task_revision)=
     (i.organization_id,i.project_id,i.task_id,latest.task_revision) AND pr.head_sha=c.head_sha
WHERE i.kind IN ('merge_pull_request','plane_running','plane_feedback','plane_review','plane_completed',
                 'plane_failed','plane_clear_transient','plane_clear_recovery_labels');

ALTER TABLE linex.task_git_observations FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.task_commands FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.task_events FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.tasks FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.task_transition_intents FORCE ROW LEVEL SECURITY;
INSERT INTO linex.provider_effect_dispatch (organization_id,effect_id,due_at)
SELECT organization_id,id,CASE WHEN disposition='pending' THEN available_at END
FROM linex.provider_effects;

ALTER TABLE linex.provider_effects ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.provider_effects FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.provider_effect_attempts ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.provider_effect_attempts FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.provider_effect_dispatch ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.provider_effect_dispatch FORCE ROW LEVEL SECURITY;
REVOKE ALL ON linex.provider_effects,linex.provider_effect_attempts,linex.provider_effect_dispatch FROM PUBLIC;
GRANT SELECT,INSERT ON linex.provider_effects,linex.provider_effect_attempts,linex.provider_effect_dispatch TO linex_runtime;
GRANT UPDATE (available_at,disposition,fence,attempts,lease_owner,lease_until,send_pending,reconciled,
              last_code,comment_id,action_id) ON linex.provider_effects TO linex_runtime;
GRANT UPDATE (due_at) ON linex.provider_effect_dispatch TO linex_runtime;

CREATE POLICY provider_effects_issue ON linex.provider_effects FOR INSERT TO linex_runtime WITH CHECK (
    linex.context_is_valid() AND organization_id=linex.context_organization_id()
    AND id=linex.try_uuid_v7(current_setting('linex.provider_effect_enqueue',true))
    AND payload_version=1 AND attempts=0 AND fence=0 AND lease_owner IS NULL AND NOT send_pending AND NOT reconciled
    AND comment_id IS NULL AND action_id IS NULL AND last_code IS NULL
    AND ((kind='plane_completed' AND disposition='pending') OR (kind<>'plane_completed' AND disposition='deferred'))
    AND EXISTS (SELECT 1 FROM linex.task_transition_intents i
                WHERE (i.organization_id,i.id)=(provider_effects.organization_id,provider_effects.id)
                  AND i.available_at=provider_effects.available_at)
);
CREATE POLICY provider_effects_work ON linex.provider_effects FOR SELECT TO linex_runtime USING (
    organization_id=linex.try_uuid_v7(current_setting('linex.organization_id',true))
    AND id=linex.try_uuid_v7(current_setting('linex.provider_effect_id',true))
    AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL
    AND current_setting('linex.user_id',true)=''
    AND (
        (current_setting('linex.context_mode',true)='provider_effect_work'
         AND current_setting('linex.system_actor',true)='manager'
         AND current_setting('linex.platform_admin_id',true)='')
        OR
        (current_setting('linex.context_mode',true)='platform_organization'
         AND linex.context_is_valid()
         AND project_id=linex.try_uuid_v7(current_setting('linex.workflow_project',true))
         AND EXISTS (SELECT 1 FROM linex.users u
                     WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true))
                       AND u.lifecycle_state='active'))
    )
);
CREATE POLICY provider_effects_update ON linex.provider_effects FOR UPDATE TO linex_runtime USING (
    organization_id=linex.try_uuid_v7(current_setting('linex.organization_id',true))
    AND id=linex.try_uuid_v7(current_setting('linex.provider_effect_id',true))
    AND current_setting('linex.user_id',true)=''
    AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL
    AND (
        (current_setting('linex.context_mode',true)='provider_effect_work'
         AND current_setting('linex.system_actor',true)='manager'
         AND current_setting('linex.platform_admin_id',true)='')
        OR
        (current_setting('linex.context_mode',true)='platform_organization'
         AND linex.context_is_valid()
         AND project_id=linex.try_uuid_v7(current_setting('linex.workflow_project',true))
         AND EXISTS (SELECT 1 FROM linex.users u
                     WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true))
                       AND u.lifecycle_state='active'))
    )
);
CREATE POLICY provider_effect_attempts_work_read ON linex.provider_effect_attempts FOR SELECT TO linex_runtime USING (
    EXISTS (SELECT 1 FROM linex.provider_effects e
            WHERE (e.organization_id,e.id)=(provider_effect_attempts.organization_id,provider_effect_attempts.effect_id))
);
CREATE POLICY provider_effect_attempts_append ON linex.provider_effect_attempts FOR INSERT TO linex_runtime WITH CHECK (
    current_setting('linex.context_mode',true)='provider_effect_work'
    AND EXISTS (SELECT 1 FROM linex.provider_effects e
                WHERE (e.organization_id,e.id,e.fence)=(provider_effect_attempts.organization_id,provider_effect_attempts.effect_id,provider_effect_attempts.fence))
);
CREATE POLICY provider_effect_dispatch_due_read ON linex.provider_effect_dispatch FOR SELECT TO linex_runtime USING (
    current_setting('linex.context_mode',true)='provider_effect_dispatch'
    AND current_setting('linex.organization_id',true)=''
    AND current_setting('linex.user_id',true)=''
    AND current_setting('linex.platform_admin_id',true)=''
    AND current_setting('linex.system_actor',true)='manager'
    AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL
    AND due_at IS NOT NULL
);
CREATE POLICY provider_effect_dispatch_work_read ON linex.provider_effect_dispatch FOR SELECT TO linex_runtime USING (
    EXISTS (SELECT 1 FROM linex.provider_effects e
            WHERE (e.organization_id,e.id)=(provider_effect_dispatch.organization_id,provider_effect_dispatch.effect_id))
);
CREATE POLICY provider_effect_dispatch_issue ON linex.provider_effect_dispatch FOR INSERT TO linex_runtime WITH CHECK (
    linex.context_is_valid() AND organization_id=linex.context_organization_id()
    AND effect_id=linex.try_uuid_v7(current_setting('linex.provider_effect_enqueue',true))
    AND EXISTS (SELECT 1 FROM linex.task_transition_intents i
                WHERE (i.organization_id,i.id)=(provider_effect_dispatch.organization_id,provider_effect_dispatch.effect_id)
                  AND provider_effect_dispatch.due_at IS NOT DISTINCT FROM
                      CASE WHEN i.kind='plane_completed' THEN i.available_at END)
);
CREATE POLICY provider_effect_dispatch_update ON linex.provider_effect_dispatch FOR UPDATE TO linex_runtime USING (
    current_setting('linex.context_mode',true) IN ('provider_effect_work','platform_organization')
    AND effect_id=linex.try_uuid_v7(current_setting('linex.provider_effect_id',true))
    AND EXISTS (SELECT 1 FROM linex.provider_effects e
                WHERE (e.organization_id,e.id)=(provider_effect_dispatch.organization_id,provider_effect_dispatch.effect_id))
) WITH CHECK (
    EXISTS (SELECT 1 FROM linex.provider_effects e
            WHERE (e.organization_id,e.id)=(provider_effect_dispatch.organization_id,provider_effect_dispatch.effect_id)
              AND provider_effect_dispatch.due_at IS NOT DISTINCT FROM
                  CASE WHEN e.disposition IN ('pending','uncertain') THEN COALESCE(e.lease_until,e.available_at) END)
);

-- Admission can lock only the retained effect's exact Plane connection.
CREATE POLICY plane_connections_effect_read ON linex.plane_connections FOR SELECT TO linex_runtime USING (
    current_setting('linex.context_mode',true)='tenant'
    AND current_setting('linex.system_actor',true)='manager'
    AND organization_id=linex.context_organization_id()
    AND EXISTS (
        SELECT 1 FROM linex.task_transition_intents i
        JOIN linex.tasks t ON (t.organization_id,t.project_id,t.id)=(i.organization_id,i.project_id,i.task_id)
        WHERE i.id=linex.try_uuid_v7(current_setting('linex.provider_effect_id',true))
          AND i.project_id=linex.try_uuid_v7(current_setting('linex.workflow_project',true))
          AND i.kind='plane_completed'
          AND (t.organization_id,t.plane_connection_id)=(plane_connections.organization_id,plane_connections.id)
    )
);
CREATE POLICY plane_connections_effect_lock ON linex.plane_connections FOR UPDATE TO linex_runtime USING (
    current_setting('linex.context_mode',true)='tenant'
    AND current_setting('linex.system_actor',true)='manager'
    AND organization_id=linex.context_organization_id()
    AND EXISTS (
        SELECT 1 FROM linex.task_transition_intents i
        JOIN linex.tasks t ON (t.organization_id,t.project_id,t.id)=(i.organization_id,i.project_id,i.task_id)
        WHERE i.id=linex.try_uuid_v7(current_setting('linex.provider_effect_id',true))
          AND i.project_id=linex.try_uuid_v7(current_setting('linex.workflow_project',true))
          AND i.kind='plane_completed'
          AND (t.organization_id,t.plane_connection_id)=(plane_connections.organization_id,plane_connections.id)
    )
) WITH CHECK (false);

ALTER TABLE linex.audit_events
    DROP CONSTRAINT audit_events_target_known,
    DROP CONSTRAINT audit_events_target_consistent,
    DROP CONSTRAINT audit_events_project_action_consistent,
    ADD CONSTRAINT audit_events_target_known CHECK (target_type IN (
        'configuration_collection','organization_collection','membership_collection','project_role_assignment_collection',
        'organization','membership','user','project_role_assignment','provider_connection','connection_operation','project','provider_effect'
    )),
    ADD CONSTRAINT audit_events_target_consistent CHECK (
        (target_type IN ('configuration_collection','organization_collection','membership_collection','project_role_assignment_collection')) =
        (target_id IS NULL)
    ),
    ADD CONSTRAINT audit_events_project_action_consistent CHECK ((action IN (
        'project_roles.list_as_admin','project_role.add','project_role.change','project_role.remove',
        'project_role.implicit_revoke','project.create','project.edit','project.enable','project.disable','project.delete',
        'project.restore','project.read_as_admin','project.recovery','project.settings.replace',
        'project.settings.read_as_admin','project.settings.history_as_admin','project.setup.start','project.setup.complete',
        'project.setup.label_intent','project.setup.label_result','project.setup.credential_use','project.setup.labels_observed',
        'project.webhook.replace','workflow.task_create','workflow.command_record','workflow.execution_create',
        'workflow.execution_append','workflow.correction_append','workflow.read_as_admin','outbox.retry','outbox.discard'
    )) = (project_id IS NOT NULL)),
    ADD CONSTRAINT audit_events_outbox_decision CHECK (
        (action IN ('outbox.retry','outbox.discard')) = (target_type='provider_effect')
        AND (target_type<>'provider_effect' OR (effective_scope='platform_organization' AND reason IS NOT NULL))
    );

-- The first reconciliation feed scans exhausted ambiguous completion comments.
-- Its durable local keyset is scoped by an immutable resource anchor.
CREATE TABLE linex.provider_reconciliation (
    organization_id uuid NOT NULL,
    id uuid NOT NULL CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    project_id uuid NOT NULL,
    anchor_task_id uuid NOT NULL,
    plane_connection_id uuid NOT NULL,
    plane_workspace text NOT NULL,
    plane_project_id text NOT NULL,
    feed text NOT NULL CHECK (feed='plane_completion_comments'),
    available_at timestamptz NOT NULL,
    fence bigint NOT NULL DEFAULT 0 CHECK (fence>=0),
    lease_owner uuid CHECK (lease_owner IS NULL OR uuid_extract_version(lease_owner) IS NOT DISTINCT FROM 7::smallint),
    lease_until timestamptz,
    cursor_id uuid CHECK (cursor_id IS NULL OR uuid_extract_version(cursor_id) IS NOT DISTINCT FROM 7::smallint),
    cursor_until timestamptz,
    PRIMARY KEY (organization_id,id),
    UNIQUE (organization_id,project_id,plane_connection_id,plane_workspace,plane_project_id,feed),
    FOREIGN KEY (organization_id,project_id,anchor_task_id,plane_connection_id,plane_workspace,plane_project_id)
        REFERENCES linex.tasks (organization_id,project_id,id,plane_connection_id,plane_workspace,plane_project_id),
    CHECK ((lease_owner IS NULL)=(lease_until IS NULL)),
    CHECK (lease_owner IS NULL OR fence>0),
    FOREIGN KEY (organization_id,project_id,plane_connection_id,plane_workspace,plane_project_id,cursor_id)
        REFERENCES linex.provider_effects (organization_id,project_id,plane_connection_id,plane_workspace,plane_project_id,id),
    CHECK ((cursor_id IS NULL)=(cursor_until IS NULL))
);
CREATE INDEX provider_reconciliation_task ON linex.provider_reconciliation
    (organization_id,project_id,anchor_task_id,plane_connection_id,plane_workspace,plane_project_id);
CREATE INDEX provider_reconciliation_cursor ON linex.provider_reconciliation
    (organization_id,project_id,plane_connection_id,plane_workspace,plane_project_id,cursor_id) WHERE cursor_id IS NOT NULL;
CREATE INDEX provider_effects_reconcile_page ON linex.provider_effects
    (organization_id,project_id,plane_connection_id,plane_workspace,plane_project_id,id)
    WHERE kind='plane_completed' AND disposition='dead_letter' AND send_pending
      AND last_code='exhausted' AND NOT reconciled;

CREATE TABLE linex.provider_reconciliation_dispatch (
    organization_id uuid NOT NULL,
    checkpoint_id uuid NOT NULL,
    due_at timestamptz NOT NULL,
    PRIMARY KEY (organization_id,checkpoint_id),
    FOREIGN KEY (organization_id,checkpoint_id) REFERENCES linex.provider_reconciliation (organization_id,id)
);
CREATE INDEX provider_reconciliation_dispatch_due ON linex.provider_reconciliation_dispatch (due_at,checkpoint_id);

ALTER TABLE linex.provider_effects NO FORCE ROW LEVEL SECURITY;
INSERT INTO linex.provider_reconciliation
    (organization_id,id,project_id,anchor_task_id,plane_connection_id,plane_workspace,plane_project_id,feed,available_at)
SELECT DISTINCT ON (organization_id,project_id,plane_connection_id,plane_workspace,plane_project_id)
    organization_id,id,project_id,task_id,plane_connection_id,plane_workspace,plane_project_id,
    'plane_completion_comments',clock_timestamp()+interval '5 minutes'
FROM linex.provider_effects WHERE kind='plane_completed' AND disposition='pending'
ORDER BY organization_id,project_id,plane_connection_id,plane_workspace,plane_project_id,id;
ALTER TABLE linex.provider_effects FORCE ROW LEVEL SECURITY;
INSERT INTO linex.provider_reconciliation_dispatch (organization_id,checkpoint_id,due_at)
SELECT organization_id,id,available_at FROM linex.provider_reconciliation;

ALTER TABLE linex.provider_reconciliation ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.provider_reconciliation FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.provider_reconciliation_dispatch ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.provider_reconciliation_dispatch FORCE ROW LEVEL SECURITY;
REVOKE ALL ON linex.provider_reconciliation,linex.provider_reconciliation_dispatch FROM PUBLIC;
GRANT SELECT,INSERT ON linex.provider_reconciliation,linex.provider_reconciliation_dispatch TO linex_runtime;
GRANT UPDATE (available_at,fence,lease_owner,lease_until,cursor_id,cursor_until) ON linex.provider_reconciliation TO linex_runtime;
GRANT UPDATE (due_at) ON linex.provider_reconciliation_dispatch TO linex_runtime;

CREATE POLICY provider_reconciliation_issue ON linex.provider_reconciliation FOR INSERT TO linex_runtime WITH CHECK (
    linex.context_is_valid() AND organization_id=linex.context_organization_id()
    AND id=linex.try_uuid_v7(current_setting('linex.provider_effect_enqueue',true))
    AND fence=0 AND lease_owner IS NULL AND cursor_id IS NULL
    AND EXISTS (
        SELECT 1 FROM linex.task_transition_intents i
        JOIN linex.tasks t ON (t.organization_id,t.project_id,t.id)=(i.organization_id,i.project_id,i.task_id)
        WHERE (i.organization_id,i.id,i.project_id,i.task_id,t.plane_connection_id,t.plane_workspace,t.plane_project_id)=
              (provider_reconciliation.organization_id,provider_reconciliation.id,provider_reconciliation.project_id,
               provider_reconciliation.anchor_task_id,provider_reconciliation.plane_connection_id,
               provider_reconciliation.plane_workspace,provider_reconciliation.plane_project_id)
          AND i.kind='plane_completed'
    )
);
CREATE POLICY provider_reconciliation_issue_read ON linex.provider_reconciliation FOR SELECT TO linex_runtime USING (
    linex.context_is_valid() AND organization_id=linex.context_organization_id()
    AND current_setting('linex.context_mode',true)='tenant'
    AND current_setting('linex.system_actor',true)='manager'
    AND project_id=linex.try_uuid_v7(current_setting('linex.workflow_project',true))
    AND id=linex.try_uuid_v7(current_setting('linex.provider_effect_enqueue',true))
);
CREATE POLICY provider_reconciliation_read ON linex.provider_reconciliation FOR SELECT TO linex_runtime USING (
    current_setting('linex.context_mode',true)='provider_reconciliation_work'
    AND current_setting('linex.user_id',true)=''
    AND current_setting('linex.platform_admin_id',true)=''
    AND current_setting('linex.system_actor',true)='manager'
    AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL
    AND organization_id=linex.try_uuid_v7(current_setting('linex.organization_id',true))
    AND id=linex.try_uuid_v7(current_setting('linex.provider_checkpoint_id',true))
);
CREATE POLICY provider_reconciliation_update ON linex.provider_reconciliation FOR UPDATE TO linex_runtime USING (
    current_setting('linex.context_mode',true)='provider_reconciliation_work'
    AND current_setting('linex.user_id',true)=''
    AND current_setting('linex.platform_admin_id',true)=''
    AND current_setting('linex.system_actor',true)='manager'
    AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL
    AND organization_id=linex.try_uuid_v7(current_setting('linex.organization_id',true))
    AND id=linex.try_uuid_v7(current_setting('linex.provider_checkpoint_id',true))
);
CREATE POLICY provider_reconciliation_dispatch_due ON linex.provider_reconciliation_dispatch FOR SELECT TO linex_runtime USING (
    current_setting('linex.context_mode',true)='provider_reconciliation_dispatch'
    AND current_setting('linex.organization_id',true)=''
    AND current_setting('linex.user_id',true)=''
    AND current_setting('linex.platform_admin_id',true)=''
    AND current_setting('linex.system_actor',true)='manager'
    AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL
);
CREATE POLICY provider_reconciliation_dispatch_read ON linex.provider_reconciliation_dispatch FOR SELECT TO linex_runtime USING (
    EXISTS (SELECT 1 FROM linex.provider_reconciliation c WHERE
        (c.organization_id,c.id)=(provider_reconciliation_dispatch.organization_id,provider_reconciliation_dispatch.checkpoint_id))
);
CREATE POLICY provider_reconciliation_dispatch_issue ON linex.provider_reconciliation_dispatch FOR INSERT TO linex_runtime WITH CHECK (
    checkpoint_id=linex.try_uuid_v7(current_setting('linex.provider_effect_enqueue',true))
    AND EXISTS (SELECT 1 FROM linex.provider_reconciliation c WHERE
        (c.organization_id,c.id,c.available_at)=(provider_reconciliation_dispatch.organization_id,
            provider_reconciliation_dispatch.checkpoint_id,provider_reconciliation_dispatch.due_at))
);
CREATE POLICY provider_reconciliation_dispatch_update ON linex.provider_reconciliation_dispatch FOR UPDATE TO linex_runtime USING (
    current_setting('linex.context_mode',true)='provider_reconciliation_work'
    AND EXISTS (SELECT 1 FROM linex.provider_reconciliation c WHERE
        (c.organization_id,c.id)=(provider_reconciliation_dispatch.organization_id,provider_reconciliation_dispatch.checkpoint_id))
) WITH CHECK (
    EXISTS (SELECT 1 FROM linex.provider_reconciliation c WHERE
        (c.organization_id,c.id,COALESCE(c.lease_until,c.available_at))=(provider_reconciliation_dispatch.organization_id,
            provider_reconciliation_dispatch.checkpoint_id,provider_reconciliation_dispatch.due_at))
);
CREATE POLICY provider_effects_reconcile_page ON linex.provider_effects FOR SELECT TO linex_runtime USING (
    current_setting('linex.context_mode',true)='provider_reconciliation_work'
    AND kind='plane_completed'
    AND EXISTS (SELECT 1 FROM linex.provider_reconciliation c WHERE
      (c.organization_id,c.project_id,c.plane_connection_id,c.plane_workspace,c.plane_project_id)=
      (provider_effects.organization_id,provider_effects.project_id,provider_effects.plane_connection_id,
       provider_effects.plane_workspace,provider_effects.plane_project_id))
);
