FROM gcr.io/oss-fuzz-base/base-builder-rust:latest@sha256:51f55e3806c7f4d44e012d9bf054662428f58e68cfbf83c8d819cdef57fe08bd
ENV RUSTUP_TOOLCHAIN=nightly-2026-12-21
RUN rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --component rust-src
COPY core $SRC/casona/core
COPY .clusterfuzzlite/build.sh $SRC/
WORKDIR $SRC/casona/core
