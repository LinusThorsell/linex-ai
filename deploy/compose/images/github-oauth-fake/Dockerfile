FROM docker.io/library/node:24.20.0-trixie@sha256:f7d34e58713740f9eef9092c0bd6ff10369d132f7238399a4b270f16d47fa608

WORKDIR /opt/linex
COPY deploy/compose/github-oauth-fake/server.mjs /opt/linex/server.mjs
RUN chmod 0555 /opt/linex/server.mjs

USER 1000:1000
ENTRYPOINT ["node", "/opt/linex/server.mjs"]
