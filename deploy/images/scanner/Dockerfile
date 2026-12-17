FROM anchore/grype:v0.124.0@sha256:4a04a5aa499cf7b31034a7a64adc098d642ab35b76535db878503dfacf8e9a77 AS grype

FROM alpine:3.25.1@sha256:deacde40308b959536d03736c06b3d40e090189155a25fe244ec5c606cf9dc2e
RUN apk upgrade --no-cache && apk add --no-cache jq ca-certificates \
  && mkdir -p /db /work && chown 1001:1001 /db /work
COPY --from=grype /grype /usr/local/bin/grype
COPY casona-scan /usr/local/bin/casona-scan
ENV GRYPE_CHECK_FOR_APP_UPDATE=false \
    GRYPE_DB_AUTO_UPDATE=false \
    GRYPE_DB_VALIDATE_AGE=false
USER 1001:1001
CMD ["sleep", "infinity"]
