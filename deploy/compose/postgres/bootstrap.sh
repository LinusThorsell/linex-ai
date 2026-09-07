#!/bin/sh
set -eu

read_secret() {
  secret_label=$1
  secret_path=$2
  if [ ! -r "$secret_path" ]; then
    echo "local PostgreSQL ${secret_label} credential file is unreadable" >&2
    return 1
  fi
  if ! secret_value=$(sed -n '1p' "$secret_path"); then
    echo "local PostgreSQL ${secret_label} credential file could not be read" >&2
    return 1
  fi
  if [ -z "$secret_value" ]; then
    echo "local PostgreSQL ${secret_label} credential file is empty" >&2
    return 1
  fi
  printf '%s' "$secret_value"
}

operator_password=$(read_secret operator "$POSTGRES_OPERATOR_PASSWORD_FILE")
migration_password=$(read_secret migration "$POSTGRES_MIGRATION_PASSWORD_FILE")
runtime_password=$(read_secret runtime "$POSTGRES_RUNTIME_PASSWORD_FILE")

export PGPASSWORD="$operator_password"
export PGCONNECT_TIMEOUT=3
unset operator_password

bootstrap_attempt=1
bootstrap_max_attempts=10
while :; do
  if psql -X --no-psqlrc --quiet --set=ON_ERROR_STOP=1 --file=- <<SQL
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
  then
    break
  else
    psql_status=$?
  fi

  # psql reserves status 2 for a lost/unavailable non-interactive connection.
  # Every statement above is idempotent so retrying that class cannot weaken the
  # role contract. SQL and contract failures use another status and fail closed.
  if [ "$psql_status" -ne 2 ]; then
    echo "local PostgreSQL bootstrap failed with a non-retryable database error" >&2
    exit "$psql_status"
  fi
  if [ "$bootstrap_attempt" -ge "$bootstrap_max_attempts" ]; then
    echo "local PostgreSQL bootstrap could not establish a stable database connection after ${bootstrap_max_attempts} attempts" >&2
    exit 2
  fi
  echo "local PostgreSQL bootstrap connection unavailable; retrying after attempt ${bootstrap_attempt}/${bootstrap_max_attempts}" >&2
  bootstrap_attempt=$((bootstrap_attempt + 1))
  sleep 1
done

unset PGPASSWORD PGCONNECT_TIMEOUT migration_password runtime_password
echo "local PostgreSQL roles satisfy the ADR-0006 bootstrap contract"
