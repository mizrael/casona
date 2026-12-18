FROM node:26.15.1-alpine@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33 AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web ./
RUN npm run build

FROM rust:1.100.1-alpine3.25@sha256:b8769b1979dc43609b76fbdedeef1cf9eab05958d18dea18cf8a73e6f50a4ba8 AS build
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
