#!/bin/sh
set -eu

runtime_password=$(sed -n '1p' "$POSTGRES_RUNTIME_PASSWORD_FILE")
operator_password=$(sed -n '1p' "$POSTGRES_OPERATOR_PASSWORD_FILE")
if [ -z "$runtime_password" ] || [ -z "$operator_password" ]; then
  echo "PostgreSQL contract credential files are empty" >&2
  exit 1
fi

export PGPASSWORD="$operator_password"
unset operator_password
psql -X --no-psqlrc --quiet --set=ON_ERROR_STOP=1 \
  --username=linex_local_operator --file=/opt/linex/postgres-catalog-contract.sql

export PGPASSWORD="$runtime_password"
unset runtime_password
psql -X --no-psqlrc --quiet --set=ON_ERROR_STOP=1 \
  --username=linex_local_manager --file=/opt/linex/postgres-runtime-contract.sql
unset PGPASSWORD

echo "PostgreSQL schema version 21, role, ownership, grant, and RLS contracts passed"
