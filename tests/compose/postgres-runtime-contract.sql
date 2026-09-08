BEGIN;

DO $contract$
BEGIN
  IF current_user <> 'linex_local_manager' THEN
    RAISE EXCEPTION 'runtime contract used the wrong login';
  END IF;
  IF (SELECT count(*) FROM linex.organizations) <> 0 THEN
    RAISE EXCEPTION 'runtime role observed tenant rows without context';
  END IF;
END
$contract$;

SELECT pg_catalog.set_config('linex.context_mode', 'identity_bootstrap', true);
SELECT pg_catalog.set_config('linex.organization_id', '', true);
SELECT pg_catalog.set_config('linex.user_id', '', true);
SELECT pg_catalog.set_config('linex.system_actor', '', true);
SELECT pg_catalog.set_config('linex.platform_admin_id', '', true);
SELECT pg_catalog.set_config('linex.correlation_id', '01991e31-6b31-7000-8000-000000000152', true);
SELECT pg_catalog.set_config('linex.bootstrap_operation', 'identity_refresh', true);
SELECT pg_catalog.set_config('linex.eligible_email', '', true);

INSERT INTO linex.users(
  id, created_at, lifecycle_state, revision, updated_at, suspended_at
) VALUES (
  '01991e31-6b31-7000-8000-000000000153', now(), 'active', 1, now(), NULL
);

SELECT pg_catalog.set_config('linex.context_mode', 'tenant', true);
SELECT pg_catalog.set_config('linex.organization_id', '01991e31-6b31-7000-8000-000000000151', true);
SELECT pg_catalog.set_config('linex.system_actor', 'manager', true);
SELECT pg_catalog.set_config('linex.bootstrap_operation', '', true);

INSERT INTO linex.organizations(
  id, created_at, display_name, lifecycle_state, revision, updated_at,
  created_by_user_id, suspended_at, authorization_generation
) VALUES (
  '01991e31-6b31-7000-8000-000000000151', now(), 'Runtime contract',
  'active', 1, now(), '01991e31-6b31-7000-8000-000000000153', NULL, 1
);

DO $contract$
BEGIN
  IF (SELECT count(*) FROM linex.organizations) <> 1 THEN
    RAISE EXCEPTION 'runtime tenant context did not reveal exactly its organization';
  END IF;
END
$contract$;

ROLLBACK;
