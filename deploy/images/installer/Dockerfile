FROM docker:29.10.2-cli@sha256:cc8dfc3346c62e18fef4a763004e6a4a09edbe23c2796b5a531bc416fea27439
RUN apk upgrade --no-cache && apk add --no-cache socat jq openssl \
  && rm /usr/local/libexec/docker/cli-plugins/docker-buildx \
  && mkdir -m 0777 /run/installer
COPY start.sh handler.sh update.sh /usr/local/bin/
ENV HOME=/tmp DOCKER_CONFIG=/tmp/.docker
ENTRYPOINT ["/usr/local/bin/start.sh"]
