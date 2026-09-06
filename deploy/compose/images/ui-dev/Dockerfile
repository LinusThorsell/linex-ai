FROM docker.io/library/node:24.20.0-trixie@sha256:f7d34e58713740f9eef9092c0bd6ff10369d132f7238399a4b270f16d47fa608

WORKDIR /workspace
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml .npmrc ./
COPY manager-ui/package.json ./manager-ui/package.json
RUN corepack install --global "pnpm@11.25.0+sha512.5cde925b4f075f725eb71fbae18a42ffe784524789f19b61c731cb8721ec28aaee160e01a8d5af4fedb2a42cdbf300efe23db356b0d4a17b4d63e11f8ab7c956" \
    && corepack pnpm install --frozen-lockfile \
    && mkdir -p /workspace/manager-ui/.svelte-kit \
    && mkdir -p /opt/linex/root-node-modules /opt/linex/ui-node-modules \
    && cp -a /workspace/node_modules/. /opt/linex/root-node-modules/ \
    && cp -a /workspace/manager-ui/node_modules/. /opt/linex/ui-node-modules/ \
    && sha256sum package.json pnpm-lock.yaml pnpm-workspace.yaml .npmrc manager-ui/package.json \
        > /opt/linex/ui-dependencies.sha256 \
    && chmod -R a+rwX /workspace/node_modules /workspace/manager-ui/node_modules /workspace/manager-ui/.svelte-kit /opt/linex

COPY deploy/compose/images/ui-dev/entrypoint.sh /usr/local/bin/linex-ui-dev
RUN chmod 0555 /usr/local/bin/linex-ui-dev

USER 1000:1000
ENTRYPOINT ["/usr/local/bin/linex-ui-dev"]
