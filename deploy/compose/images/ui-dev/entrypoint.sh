#!/bin/sh
set -eu

if [ ! -d /workspace/node_modules/.pnpm ]; then
  cp -a /opt/linex/root-node-modules/. /workspace/node_modules/
fi
if [ ! -e /workspace/manager-ui/node_modules/vite ]; then
  cp -a /opt/linex/ui-node-modules/. /workspace/manager-ui/node_modules/
fi

exec corepack pnpm --filter @linex/manager-ui exec vite dev \
  --host 0.0.0.0 \
  --port 5173 \
  --strictPort
