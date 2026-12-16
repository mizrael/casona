FROM node:26.15.0-alpine@sha256:df75aada7d777a1df91caffb68473c444bd6c9704280d878e6d66b4f638a58d3 AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web ./
RUN npm run build

FROM rust:1.100.1-alpine3.25@sha256:f587195ee282d37eb3c3e28484e447e299e2ff1d397b88c97aa9aa69b2f79910 AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY core/Cargo.toml core/Cargo.lock ./
RUN mkdir src && touch src/lib.rs && echo 'fn main() {}' > src/main.rs \
    && cargo build --release --locked --bin casona \
    && cargo clean --release --locked -p casona \
    && rm src/lib.rs src/main.rs
COPY core/migrations migrations
COPY core/src src
ARG CASONA_REVISION
RUN cargo build --release --locked && mkdir /data

FROM gcr.io/distroless/static-debian13:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5
COPY --from=build /src/target/release/casona /casona
COPY --from=build --chown=65532:65532 /data /data
COPY --from=web /web/dist /web
ENV CASONA_WEB=/web
USER 65532:65532
EXPOSE 8443
VOLUME /data
ENTRYPOINT ["/casona"]
CMD ["serve"]
