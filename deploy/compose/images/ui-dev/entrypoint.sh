#!/bin/sh
set -eu

dependency_marker=/workspace/node_modules/.linex-ui-dependencies.sha256

if [ ! -d /workspace/node_modules/.pnpm ] \
  || ! cmp -s /opt/linex/ui-dependencies.sha256 "$dependency_marker"; then
  find /workspace/node_modules -mindepth 1 -maxdepth 1 -exec rm -rf -- {} +
  find /workspace/manager-ui/node_modules -mindepth 1 -maxdepth 1 -exec rm -rf -- {} +
  cp -R /opt/linex/root-node-modules/. /workspace/node_modules/
  cp -R /opt/linex/ui-node-modules/. /workspace/manager-ui/node_modules/
  cp /opt/linex/ui-dependencies.sha256 "$dependency_marker"
fi

exec corepack pnpm --filter @linex/manager-ui exec vite dev \
  --host 0.0.0.0 \
  --port 5173 \
  --strictPort
