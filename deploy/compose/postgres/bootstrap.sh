#!/bin/sh
set -eu

operator_password=$(sed -n '1p' "$POSTGRES_OPERATOR_PASSWORD_FILE")
migration_password=$(sed -n '1p' "$POSTGRES_MIGRATION_PASSWORD_FILE")
runtime_password=$(sed -n '1p' "$POSTGRES_RUNTIME_PASSWORD_FILE")
if [ -z "$operator_password" ] || [ -z "$migration_password" ] || [ -z "$runtime_password" ]; then
  echo "local PostgreSQL credential files are empty" >&2
  exit 1
fi

export PGPASSWORD="$operator_password"
unset operator_password

psql -X --no-psqlrc --quiet --set=ON_ERROR_STOP=1 --file=- <<SQL
DO \$bootstrap\$
BEGIN
  IF NOT EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'linex_runtime') THEN
    CREATE ROLE linex_runtime NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS INHERIT;
  END IF;
  IF NOT EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'linex_local_migrator') THEN
    CREATE ROLE linex_local_migrator LOGIN PASSWORD '${migration_password}' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS NOINHERIT;
  END IF;
  IF NOT EXISTS (SELECT FROM pg_catalog.pg_roles WHERE rolname = 'linex_local_manager') THEN
    CREATE ROLE linex_local_manager LOGIN PASSWORD '${runtime_password}' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS INHERIT;
  END IF;
END
\$bootstrap\$;

ALTER ROLE linex_local_migrator PASSWORD '${migration_password}';
ALTER ROLE linex_local_manager PASSWORD '${runtime_password}';

DO \$contract\$
BEGIN
  IF NOT EXISTS (
    SELECT FROM pg_catalog.pg_roles
    WHERE rolname = 'linex_runtime' AND NOT rolcanlogin AND NOT rolsuper
      AND NOT rolcreatedb AND NOT rolcreaterole AND NOT rolreplication
      AND NOT rolbypassrls AND rolinherit
  ) OR NOT EXISTS (
    SELECT FROM pg_catalog.pg_roles
    WHERE rolname = 'linex_local_migrator' AND rolcanlogin AND NOT rolsuper
      AND NOT rolcreatedb AND NOT rolcreaterole AND NOT rolreplication
      AND NOT rolbypassrls AND NOT rolinherit
  ) OR NOT EXISTS (
    SELECT FROM pg_catalog.pg_roles
    WHERE rolname = 'linex_local_manager' AND rolcanlogin AND NOT rolsuper
      AND NOT rolcreatedb AND NOT rolcreaterole AND NOT rolreplication
      AND NOT rolbypassrls AND rolinherit
  ) THEN
    RAISE EXCEPTION 'existing local role attributes violate ADR-0006';
  END IF;
END
\$contract\$;

GRANT linex_runtime TO linex_local_manager WITH INHERIT TRUE, SET FALSE, ADMIN FALSE;
REVOKE ALL PRIVILEGES ON DATABASE linex_local FROM PUBLIC;
GRANT CONNECT, CREATE ON DATABASE linex_local TO linex_local_migrator;
GRANT CONNECT ON DATABASE linex_local TO linex_local_manager;
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
SQL

unset PGPASSWORD migration_password runtime_password
echo "local PostgreSQL roles satisfy the ADR-0006 bootstrap contract"
