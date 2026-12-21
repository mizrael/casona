#!/bin/bash -eu
export HOST_CFLAGS="-O1 -fno-omit-frame-pointer -gline-tables-only"
cp fuzz/Cargo.lock /tmp/Cargo.lock
cargo fetch --locked --manifest-path fuzz/Cargo.toml
CARGO_NET_OFFLINE=true cargo fuzz build -O --debug-assertions
cmp fuzz/Cargo.lock /tmp/Cargo.lock
targets=$(cargo fuzz list)
[ -n "$targets" ]
for target in $targets; do
  cp "fuzz/target/x86_64-unknown-linux-gnu/release/$target" "$OUT/"
  if [ -d "fuzz/seeds/$target" ]; then
    zip -jq "$OUT/${target}_seed_corpus.zip" "fuzz/seeds/$target"/*
  fi
done
