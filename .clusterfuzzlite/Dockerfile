FROM gcr.io/oss-fuzz-base/base-builder-rust:latest@sha256:f17ba485c16f614eb1d19f8ca89bf8904b5ce6416f9a367617cd65e5107bf749
ENV RUSTUP_TOOLCHAIN=nightly-2026-12-21
RUN rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --component rust-src
COPY core $SRC/casona/core
COPY .clusterfuzzlite/build.sh $SRC/
WORKDIR $SRC/casona/core
