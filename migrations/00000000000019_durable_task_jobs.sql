-- Schema-19 internal jobs. Provider effects remain in task_transition_intents.
ALTER TABLE linex.task_transition_intents
    ADD CONSTRAINT task_transition_intents_job_scope
        UNIQUE (organization_id,id,project_id,task_id,task_revision,kind),
    ADD CONSTRAINT task_transition_intents_job_execution
        UNIQUE (organization_id,id,execution_id);

CREATE TABLE linex.task_jobs (
    organization_id uuid NOT NULL,
    id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    task_revision bigint NOT NULL,
    execution_id uuid,
    kind text NOT NULL CHECK (kind IN (
        'prepare_attempt','provision_worker','run_readiness','run_implementation',
        'verify_and_publish','cleanup_worker','verify_merge'
    )),
    payload_version integer NOT NULL CHECK (payload_version>0),
    priority smallint NOT NULL CHECK (priority BETWEEN 0 AND 100),
    available_at timestamptz NOT NULL,
    attempts smallint NOT NULL DEFAULT 0 CHECK (attempts>=0),
    fence bigint NOT NULL DEFAULT 0 CHECK (fence>=0 AND fence=attempts),
    lease_owner uuid CHECK (lease_owner IS NULL OR uuid_extract_version(lease_owner) IS NOT DISTINCT FROM 7::smallint),
    lease_started_at timestamptz,
    lease_until timestamptz,
    last_error text CHECK (last_error IN ('unavailable','lease_expired','released','unsupported_payload','invalid_observation','stale')),
    disposition text CHECK (disposition IN ('completed','stale','dead_letter')),
    finished_at timestamptz,
    result_revision bigint,
    PRIMARY KEY (organization_id,id),
    UNIQUE (organization_id,id,kind,priority),
    FOREIGN KEY (organization_id,id,project_id,task_id,task_revision,kind)
        REFERENCES linex.task_transition_intents (organization_id,id,project_id,task_id,task_revision,kind),
    FOREIGN KEY (organization_id,id,execution_id)
        REFERENCES linex.task_transition_intents (organization_id,id,execution_id),
    FOREIGN KEY (organization_id,project_id,task_id,result_revision)
        REFERENCES linex.task_events (organization_id,project_id,task_id,revision),
    CHECK (kind IN ('prepare_attempt','verify_merge') OR execution_id IS NOT NULL),
    CHECK ((lease_owner IS NULL AND lease_started_at IS NULL AND lease_until IS NULL)
        OR (lease_owner IS NOT NULL AND lease_started_at IS NOT NULL AND lease_until IS NOT NULL
            AND lease_until>lease_started_at AND disposition IS NULL AND fence>0)),
    CHECK ((disposition IS NULL)=(finished_at IS NULL)),
    CHECK (disposition IS DISTINCT FROM 'dead_letter' OR last_error IS NOT NULL),
    CHECK (result_revision IS NULL OR (disposition IS NOT DISTINCT FROM 'completed' AND result_revision>task_revision))
);
CREATE INDEX task_jobs_result_event ON linex.task_jobs
    (organization_id,project_id,task_id,result_revision) WHERE result_revision IS NOT NULL;

-- Contains routing metadata only. An inactive row has no due timestamp.
CREATE TABLE linex.task_job_dispatch (
    organization_id uuid NOT NULL,
    job_id uuid NOT NULL,
    kind text NOT NULL,
    priority smallint NOT NULL,
    due_at timestamptz,
    PRIMARY KEY (organization_id,job_id),
    FOREIGN KEY (organization_id,job_id,kind,priority)
        REFERENCES linex.task_jobs (organization_id,id,kind,priority)
);
CREATE INDEX task_job_dispatch_due ON linex.task_job_dispatch
    (kind,due_at,priority DESC,job_id) WHERE due_at IS NOT NULL;

-- Migration ownership is sufficient for the backfill. FORCE is restored
-- before the migration commits, along with the new tables' forced RLS.
ALTER TABLE linex.task_transition_intents NO FORCE ROW LEVEL SECURITY;
INSERT INTO linex.task_jobs
    (organization_id,id,project_id,task_id,task_revision,execution_id,kind,payload_version,priority,available_at)
SELECT organization_id,id,project_id,task_id,task_revision,execution_id,kind,1,
       CASE WHEN kind='cleanup_worker' THEN 100 ELSE 0 END,available_at
FROM linex.task_transition_intents
WHERE kind IN ('prepare_attempt','provision_worker','run_readiness','run_implementation',
               'verify_and_publish','cleanup_worker','verify_merge');
ALTER TABLE linex.task_transition_intents FORCE ROW LEVEL SECURITY;
INSERT INTO linex.task_job_dispatch (organization_id,job_id,kind,priority,due_at)
SELECT organization_id,id,kind,priority,available_at FROM linex.task_jobs;

ALTER TABLE linex.task_jobs ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.task_jobs FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.task_job_dispatch ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.task_job_dispatch FORCE ROW LEVEL SECURITY;
REVOKE ALL ON linex.task_jobs,linex.task_job_dispatch FROM PUBLIC;
GRANT SELECT,INSERT ON linex.task_jobs,linex.task_job_dispatch TO linex_runtime;
GRANT UPDATE (available_at,attempts,fence,lease_owner,lease_started_at,lease_until,last_error,
              disposition,finished_at,result_revision) ON linex.task_jobs TO linex_runtime;
GRANT UPDATE (due_at) ON linex.task_job_dispatch TO linex_runtime;

CREATE POLICY task_jobs_enqueue ON linex.task_jobs FOR INSERT TO linex_runtime WITH CHECK (
    linex.context_is_valid()
    AND organization_id=linex.context_organization_id()
    AND id=linex.try_uuid_v7(current_setting('linex.task_job_enqueue',true))
    AND payload_version=1 AND attempts=0 AND fence=0 AND lease_owner IS NULL
    AND disposition IS NULL AND last_error IS NULL
    AND EXISTS (
        SELECT 1 FROM linex.task_transition_intents i
        WHERE (i.organization_id,i.id,i.project_id,i.task_id,i.task_revision,i.kind)=
              (task_jobs.organization_id,task_jobs.id,task_jobs.project_id,task_jobs.task_id,task_jobs.task_revision,task_jobs.kind)
          AND i.available_at=task_jobs.available_at AND i.execution_id IS NOT DISTINCT FROM task_jobs.execution_id
    )
);
CREATE POLICY task_jobs_read ON linex.task_jobs FOR SELECT TO linex_runtime USING (
    linex.context_is_valid() AND organization_id=linex.context_organization_id()
    AND id=linex.try_uuid_v7(current_setting('linex.task_job_enqueue',true))
    AND EXISTS (SELECT 1 FROM linex.task_transition_intents i
                WHERE (i.organization_id,i.id)=(task_jobs.organization_id,task_jobs.id))
);
CREATE POLICY task_jobs_retained_read ON linex.task_jobs FOR SELECT TO linex_runtime USING (
    current_setting('linex.context_mode',true)='task_job_work'
    AND current_setting('linex.user_id',true)=''
    AND current_setting('linex.platform_admin_id',true)=''
    AND current_setting('linex.system_actor',true)='manager'
    AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL
    AND organization_id=linex.try_uuid_v7(current_setting('linex.organization_id',true))
    AND id=linex.try_uuid_v7(current_setting('linex.task_job_id',true))
);
CREATE POLICY task_jobs_retained_update ON linex.task_jobs FOR UPDATE TO linex_runtime USING (
    current_setting('linex.context_mode',true)='task_job_work'
    AND current_setting('linex.user_id',true)=''
    AND current_setting('linex.platform_admin_id',true)=''
    AND current_setting('linex.system_actor',true)='manager'
    AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL
    AND organization_id=linex.try_uuid_v7(current_setting('linex.organization_id',true))
    AND id=linex.try_uuid_v7(current_setting('linex.task_job_id',true))
);

CREATE POLICY task_job_dispatch_due_read ON linex.task_job_dispatch FOR SELECT TO linex_runtime USING (
    current_setting('linex.context_mode',true)='task_job_dispatch'
    AND current_setting('linex.organization_id',true)=''
    AND current_setting('linex.user_id',true)=''
    AND current_setting('linex.platform_admin_id',true)=''
    AND current_setting('linex.system_actor',true)='manager'
    AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL
    AND due_at IS NOT NULL
);
CREATE POLICY task_job_dispatch_enqueue ON linex.task_job_dispatch FOR INSERT TO linex_runtime WITH CHECK (
    linex.context_is_valid()
    AND organization_id=linex.context_organization_id()
    AND job_id=linex.try_uuid_v7(current_setting('linex.task_job_enqueue',true))
    AND EXISTS (SELECT 1 FROM linex.task_jobs j
                WHERE (j.organization_id,j.id,j.kind,j.priority)=(task_job_dispatch.organization_id,task_job_dispatch.job_id,task_job_dispatch.kind,task_job_dispatch.priority)
                  AND j.available_at=task_job_dispatch.due_at AND j.attempts=0)
);
CREATE POLICY task_job_dispatch_work_read ON linex.task_job_dispatch FOR SELECT TO linex_runtime USING (
    EXISTS (SELECT 1 FROM linex.task_jobs j
            WHERE (j.organization_id,j.id)=(task_job_dispatch.organization_id,task_job_dispatch.job_id))
);
CREATE POLICY task_job_dispatch_update ON linex.task_job_dispatch FOR UPDATE TO linex_runtime USING (
    current_setting('linex.context_mode',true)='task_job_work'
    AND job_id=linex.try_uuid_v7(current_setting('linex.task_job_id',true)) AND
    EXISTS (SELECT 1 FROM linex.task_jobs j
            WHERE (j.organization_id,j.id)=(task_job_dispatch.organization_id,task_job_dispatch.job_id))
) WITH CHECK (
    EXISTS (SELECT 1 FROM linex.task_jobs j
            WHERE (j.organization_id,j.id)=(task_job_dispatch.organization_id,task_job_dispatch.job_id)
              AND task_job_dispatch.due_at IS NOT DISTINCT FROM
                  CASE WHEN j.disposition IS NULL THEN COALESCE(j.lease_until,j.available_at) END)
);
