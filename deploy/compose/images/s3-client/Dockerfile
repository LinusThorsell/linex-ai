FROM docker.io/library/node:24.20.0-trixie@sha256:f7d34e58713740f9eef9092c0bd6ff10369d132f7238399a4b270f16d47fa608

COPY deploy/compose/s3/client.mjs /opt/linex/s3-client.mjs
COPY tests/compose/stack-probe.mjs /opt/linex/stack-probe.mjs
RUN chmod 0555 /opt/linex/s3-client.mjs /opt/linex/stack-probe.mjs
USER 1000:1000
ENTRYPOINT []
CMD ["node", "/opt/linex/s3-client.mjs", "roundtrip"]
