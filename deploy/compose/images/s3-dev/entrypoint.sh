#!/bin/sh
set -eu

access_key=$(sed -n '1p' "$LINEX_S3_ACCESS_KEY_FILE")
secret_key=$(sed -n '1p' "$LINEX_S3_SECRET_KEY_FILE")
if [ -z "$access_key" ] || [ -z "$secret_key" ]; then
  echo "local object-store credential files are empty" >&2
  exit 1
fi

export ROOT_ACCESS_KEY_ID="$access_key"
export ROOT_SECRET_ACCESS_KEY="$secret_key"
unset access_key secret_key LINEX_S3_ACCESS_KEY_FILE LINEX_S3_SECRET_KEY_FILE

exec /usr/local/bin/versitygw posix /var/lib/linex-s3
