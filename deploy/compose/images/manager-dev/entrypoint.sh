#!/bin/sh
set -eu

exec watchexec \
  --emit-events-to=environment \
  --exts=rs,toml,sql \
  --restart \
  --watch=/workspace/Cargo.toml \
  --watch=/workspace/Cargo.lock \
  --watch=/workspace/crates \
  --watch=/workspace/migrations \
  -- \
  cargo run --offline --locked -p linex-manager -- serve
