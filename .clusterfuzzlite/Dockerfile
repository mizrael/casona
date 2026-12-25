FROM gcr.io/oss-fuzz-base/base-builder-rust:latest@sha256:7fdc970718a07947e79c44590bd26503ed46eb7c691fbef0214f7a9278c1d089
ENV RUSTUP_TOOLCHAIN=nightly-2026-12-21
RUN rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --component rust-src
COPY core $SRC/casona/core
COPY .clusterfuzzlite/build.sh $SRC/
WORKDIR $SRC/casona/core
