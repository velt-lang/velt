#!/usr/bin/env bash
# Builds every program of this folder into <out>: build.sh <velt> <out>. VELT_ZIG names the pinned
# zig (scripts/fetch-zig.sh). The Rust server is built with cargo.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
velt=$1 out=$2
mkdir -p "$out"
cd "$here"
for p in render/scale:scale store/store:store move/server:move http/server:server http/module:module stream/server:stream; do
  "$velt" build --release "${p%%:*}.velt" -o "$out/${p##*:}"
done
clang -O2 -Wall -pthread -o "$out/machine" render/machine.c
clang -O2 -Wall -pthread -o "$out/load" load/load.c -lm
if [ "${RUST:-1}" = 1 ]; then
  (cd rust && CARGO_TARGET_DIR="$out/rust-target" cargo build --release -q)
  cp "$out/rust-target/release/ssr-cores" "$out/ssr-cores"
fi
