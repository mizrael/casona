FROM node:24-alpine AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web ./
RUN npm run build

FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY core/Cargo.toml core/Cargo.lock ./
COPY core/migrations migrations
COPY core/src src
RUN cargo build --release --locked && mkdir /data

FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=build /src/target/release/casona /casona
COPY --from=build --chown=65532:65532 /data /data
COPY --from=web /web/dist /web
ENV CASONA_WEB=/web
USER 65532:65532
EXPOSE 8443
VOLUME /data
ENTRYPOINT ["/casona"]
CMD ["serve"]
