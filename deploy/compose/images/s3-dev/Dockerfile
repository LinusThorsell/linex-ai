FROM docker.io/versity/versitygw:v1.7.0@sha256:c4cbd9d9cb8dedbb055ac788dbd02635651b9b1cebac95b095b3217231aa87ad

RUN mkdir -p /var/lib/linex-s3 \
    && chmod 0777 /var/lib/linex-s3
COPY deploy/compose/images/s3-dev/entrypoint.sh /usr/local/bin/linex-s3-entrypoint
COPY deploy/compose/images/s3-dev/healthcheck.sh /usr/local/bin/linex-s3-healthcheck
RUN chmod 0555 /usr/local/bin/linex-s3-entrypoint /usr/local/bin/linex-s3-healthcheck

USER 1000:1000
ENTRYPOINT ["/usr/local/bin/linex-s3-entrypoint"]
