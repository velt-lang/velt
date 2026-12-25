#!/bin/bash
# Hello world's cost with std's writer of stdout (#2196), base against head: lines of release IR
# per target (as crates/veltc/tests/start_up_ir_size.rs counts them) and the instructions of one
# run under cachegrind, both built here with release compilers and release runtimes.
#
#   bench/stdout_hello_ab.sh <base-ref> <head-ref> [work-dir]
#
# Linux with valgrind; run base and head on the same machine. Each ref gets a worktree and a
# target directory of its own under the work directory (default ~/velt-build/stdout-hello).
set -eu
. "$(dirname "${BASH_SOURCE[0]}")/pinned_zig.sh"
base=$1
head=$2
W=${3:-$HOME/velt-build/stdout-hello}
repo=$(git rev-parse --show-toplevel)
mkdir -p "$W"
for ref in "$base" "$head"; do
  name=$(git -C "$repo" rev-parse --short "$ref")
  tree=$W/tree-$name
  [ -d "$tree" ] || git -C "$repo" worktree add -q --detach "$tree" "$ref"
  export CARGO_TARGET_DIR=$W/target-$name CARGO_INCREMENTAL=0
  (cd "$tree" && cargo build -q --release -p veltc --bin velt)
  (cd "$tree" && cargo build -q --release $(ls -d crates/velt_rt crates/velt_rt_shared crates/velt_support 2>/dev/null | sed 's|/*$||; s|.*/|-p |'))
  d=$W/run-$name
  mkdir -p "$d/home"
  printf 'function main() {\n  console.log("hi");\n}\n' > "$d/main.velt"
  velt=$CARGO_TARGET_DIR/release/velt
  for t in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu aarch64-apple-darwin x86_64-pc-windows-msvc; do
    lines=$(cd "$d" && env -u VELT_CPU VELT_HOME="$d/home" VELT_STD="$tree/std" \
      "$velt" build main.velt --release --emit llvm --target "$t" | wc -l)
    echo "$name $t: $lines lines of release IR"
  done
  (cd "$d" && VELT_HOME="$d/home" VELT_STD="$tree/std" "$velt" build main.velt --release -o hello)
  refs=$(cd "$d" && valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null ./hello 2>&1 >/dev/null |
    grep -o 'I *refs: *[0-9,]*' | grep -o '[0-9,]*$')
  echo "$name run: $refs instructions, binary $(stat -c %s "$d/hello") bytes"
done
