FROM docker.io/library/rust:1.98.0-trixie@sha256:620dbcd124499c59e2406d3741574b5c5838cf9eb9656f0c3a03948f79b02959

ARG TARGETARCH

RUN rustup toolchain install 1.98.1 --profile minimal --component clippy,rustfmt \
    && rustup default 1.98.1 \
    && case "$TARGETARCH" in \
         amd64) archive_arch=x86_64-unknown-linux-gnu; archive_sha=cafc381f74e95f8e93e796ef590c7cbbf3409dda6d56cf3dee6109c10e5188ee ;; \
         arm64) archive_arch=aarch64-unknown-linux-gnu; archive_sha=217e564946fec9911279c455e174e938d497480792a342c28712e50346cc0140 ;; \
         *) echo "unsupported architecture: $TARGETARCH" >&2; exit 1 ;; \
       esac \
    && archive="watchexec-2.5.1-${archive_arch}.tar.xz" \
    && curl --fail --silent --show-error --location --output "/tmp/${archive}" "https://github.com/watchexec/watchexec/releases/download/v2.5.1/${archive}" \
    && echo "${archive_sha}  /tmp/${archive}" | sha256sum --check --strict \
    && tar --extract --xz --file "/tmp/${archive}" --directory /tmp \
    && install --mode=0755 "/tmp/watchexec-2.5.1-${archive_arch}/watchexec" /usr/local/bin/watchexec \
    && rm -rf "/tmp/${archive}" "/tmp/watchexec-2.5.1-${archive_arch}"

WORKDIR /workspace
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY migrations ./migrations
RUN cargo fetch --locked \
    && mkdir -p /workspace/target /usr/local/cargo/git /usr/local/cargo/registry \
    && chmod -R a+rwX /workspace/target /usr/local/cargo/git /usr/local/cargo/registry

COPY deploy/compose/images/manager-dev/entrypoint.sh /usr/local/bin/linex-manager-watch
RUN chmod 0555 /usr/local/bin/linex-manager-watch

USER 1000:1000
ENTRYPOINT ["/usr/local/bin/linex-manager-watch"]
