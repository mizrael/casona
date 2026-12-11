FROM node:24.24.0-alpine@sha256:0b019592717d952c939500c73f855a8441f7b6d0b9ad4b4cdcaf086c7de477c4 AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web ./
RUN npm run build

FROM rust:1.100.1-alpine3.24@sha256:18f976945a72e7862f00f6aa3b3c96e4abb0db4316dbb098498b0eb1b936c915 AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY core/Cargo.toml core/Cargo.lock ./
COPY core/migrations migrations
COPY core/src src
RUN cargo build --release --locked && mkdir /data

FROM gcr.io/distroless/static-debian12:nonroot@sha256:afa5c872c891853ca7fcf1f12c3edb23f7eeef36189728842dd51042ff57f7ab
COPY --from=build /src/target/release/casona /casona
COPY --from=build --chown=65532:65532 /data /data
COPY --from=web /web/dist /web
ENV CASONA_WEB=/web
USER 65532:65532
EXPOSE 8443
VOLUME /data
ENTRYPOINT ["/casona"]
CMD ["serve"]
