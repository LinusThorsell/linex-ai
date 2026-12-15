DO $contract$
DECLARE
  role_count integer;
  runtime_member_count integer;
  migration_count integer;
  dirty_count integer;
BEGIN
  SELECT count(*) INTO role_count
  FROM pg_catalog.pg_roles
  WHERE (rolname = 'linex_runtime' AND NOT rolcanlogin AND NOT rolsuper
         AND NOT rolcreatedb AND NOT rolcreaterole AND NOT rolreplication
         AND NOT rolbypassrls AND rolinherit)
     OR (rolname = 'linex_local_migrator' AND rolcanlogin AND NOT rolsuper
         AND NOT rolcreatedb AND NOT rolcreaterole AND NOT rolreplication
         AND NOT rolbypassrls AND NOT rolinherit)
     OR (rolname = 'linex_local_manager' AND rolcanlogin AND NOT rolsuper
         AND NOT rolcreatedb AND NOT rolcreaterole AND NOT rolreplication
         AND NOT rolbypassrls AND rolinherit);
  IF role_count <> 3 THEN
    RAISE EXCEPTION 'ADR-0006 role attributes differ from the expected local model';
  END IF;

  SELECT count(*) INTO runtime_member_count
  FROM pg_catalog.pg_auth_members membership
  JOIN pg_catalog.pg_roles member ON member.oid = membership.member
  JOIN pg_catalog.pg_roles inherited ON inherited.oid = membership.roleid
  WHERE member.rolname = 'linex_local_manager'
    AND inherited.rolname = 'linex_runtime'
    AND membership.inherit_option
    AND NOT membership.set_option
    AND NOT membership.admin_option;
  IF runtime_member_count <> 1 THEN
    RAISE EXCEPTION 'runtime login membership differs from ADR-0006';
  END IF;

  SELECT count(*), count(*) FILTER (WHERE NOT success)
  INTO migration_count, dirty_count
  FROM linex._sqlx_migrations;
  IF migration_count <> 29 OR dirty_count <> 0
     OR (SELECT max(version) FROM linex._sqlx_migrations) <> 29 THEN
    RAISE EXCEPTION 'schema history is not clean at exact version 29';
  END IF;

  IF (SELECT count(*) FROM pg_catalog.pg_attribute attribute
      WHERE (attribute.attrelid,attribute.attname,attribute.atttypid) IN (
        ('linex.tasks'::regclass,'work_item_eligibility_setup_at','timestamptz'::regtype),
        ('linex.tasks'::regclass,'work_item_eligibility_setup_number','bigint'::regtype),
        ('linex.projects'::regclass,'latest_setup_number','bigint'::regtype)
      )
      AND NOT attribute.attnotnull AND NOT attribute.atthasdef AND NOT attribute.attisdropped
      AND pg_catalog.has_column_privilege('linex_runtime', attribute.attrelid, attribute.attnum, 'UPDATE')
  ) <> 3 THEN
    RAISE EXCEPTION 'schema 21 task eligibility setup evidence differs from the expected catalog';
  END IF;

  IF (SELECT count(*) FROM pg_catalog.pg_policy p
      JOIN pg_catalog.pg_class c ON c.oid=p.polrelid
      WHERE c.relnamespace='linex'::regnamespace
        AND p.polname LIKE '%browser_refresh%') <> 11 THEN
    RAISE EXCEPTION 'schema 21 browser Plane refresh policy inventory differs';
  END IF;

  IF (SELECT pg_catalog.pg_get_userbyid(nspowner) FROM pg_catalog.pg_namespace WHERE nspname = 'linex')
       <> 'linex_local_migrator'
     OR EXISTS (
       SELECT FROM pg_catalog.pg_class relation
       JOIN pg_catalog.pg_namespace namespace ON namespace.oid = relation.relnamespace
       WHERE namespace.nspname = 'linex'
         AND relation.relkind IN ('r', 'p', 'v', 'm', 'S', 'f')
         AND pg_catalog.pg_get_userbyid(relation.relowner) <> 'linex_local_migrator'
     ) THEN
    RAISE EXCEPTION 'migration role does not own every Linex schema object';
  END IF;

  IF (SELECT count(*) FROM pg_catalog.pg_class relation
    JOIN pg_catalog.pg_namespace namespace ON namespace.oid = relation.relnamespace
    WHERE namespace.nspname = 'linex'
      AND relation.relname IN (
        'users', 'organizations', 'github_identities', 'github_verified_emails',
        'oauth_authorization_attempts', 'oauth_completion_results', 'sessions',
        'oauth_rate_limit_buckets', 'organization_memberships', 'audit_events',
        'platform_idempotency_records', 'organization_idempotency_records',
        'projects', 'project_role_assignments',
        'plane_connections', 'plane_credential_versions', 'plane_connection_operations',
        'plane_discovered_projects', 'plane_connection_observations',
        'plane_connection_limits', 'plane_connection_idempotency',
        'credential_key_references', 'credential_key_rotations', 'credential_key_write_gate',
        'codex_credential_heads', 'codex_credential_versions', 'codex_device_attempts',
        'organization_secrets', 'secret_value_versions', 'secret_value_envelopes', 'secret_oci_check_targets',
        'project_secret_grants', 'settings_secret_context', 'settings_secret_references', 'execution_secret_pins',
        'codex_refresh_current', 'codex_use_state', 'codex_execution_uses', 'codex_queue_reconciliation',
        'github_connections', 'github_connection_operations', 'github_repositories',
        'github_installation_candidates', 'github_installation_discoveries',
        'github_repository_selections', 'github_connection_observations',
        'github_permission_observations', 'github_connection_idempotency',
        'github_installation_budgets', 'github_app_user_budgets',
        'github_installation_routes', 'github_lifecycle_deliveries',
        'github_lifecycle_repository_removals',
        'project_provider_mappings','project_lifecycle_records','project_creation_idempotency','project_settings_revisions','project_settings_heads',
        'project_webhooks','project_webhook_routes','project_webhook_versions',
        'project_setup_operations','project_setup_idempotency','project_setup_label_intents',
        'project_setup_label_results','project_setup_observations','project_webhook_receipts',
        'project_setup_provider_leases','project_setup_label_coordination',
        'tasks','task_deliveries','task_commands','task_events','executions',
        'execution_snapshots','execution_snapshot_items','execution_events',
        'execution_assignments','execution_runtime','execution_stage_results',
        'execution_results','execution_corrections', 'provider_delivery_identities',
        'plane_ingested_deliveries','plane_ingestion_queue','task_git_observations','task_transition_intents','task_job_dispatch','task_jobs',
        'provider_effects','provider_effect_attempts','provider_effect_dispatch',
        'provider_reconciliation','provider_reconciliation_dispatch','task_sync_health','project_task_git_bindings'
      )
      AND relation.relrowsecurity AND relation.relforcerowsecurity
  ) <> 96 THEN
    RAISE EXCEPTION 'Linex tenant-table RLS is not enabled and forced';
  END IF;
END
$contract$;
