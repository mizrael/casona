FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY migrations migrations
COPY src src
RUN cargo build --release --locked && mkdir /data

FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=build /src/target/release/casona /casona
COPY --from=build --chown=65532:65532 /data /data
USER 65532:65532
EXPOSE 8443
VOLUME /data
ENTRYPOINT ["/casona"]
CMD ["serve"]
