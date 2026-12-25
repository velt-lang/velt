#!/usr/bin/env bash
# Rows of the append-at-length work (#4109, #4110) from fresh builds: for each commit, a clean
# checkout and a new CARGO_TARGET_DIR with the release compiler and release runtime library;
# each program is built with that compiler and its own std, no build cache, and counted with
# cachegrind (`--release`). The rows: bench/ops/matmul_index.velt and the vs-csharp programs.
#
#   bench/compile/fresh_rows.sh <repo> <work dir> <vs-csharp bench dir> <commit>...
#
# Prints `<commit> <row> instr=<n>` lines. Needs valgrind, and about 4 GB per commit.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
repo=$1 work=$2 bench=$3
shift 3
mkdir -p "$work"
instr() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,
}
declare -A n=([btree]=4000000 [dlist]=3000000 [hashmap]=2000000 [heap]=2000000 [radix]=1500000
  [rbtree]=1500000 [rtree]=400000 [skiplist]=1000000 [unionfind]=4000000)
for c in "$@"; do
  tree=$work/tree-$c
  [ -d "$tree" ] || git -C "$repo" worktree add -q --detach "$tree" "$c"
  export CARGO_TARGET_DIR=$work/target-$c
  cargo build -q --release --manifest-path "$tree/Cargo.toml" -p veltc --bin velt
  cargo build -q --release --manifest-path "$tree/Cargo.toml" $(ls -d "$tree"/crates/velt_rt "$tree"/crates/velt_rt_shared "$tree"/crates/velt_support 2>/dev/null | sed 's|/*$||; s|.*/|-p |')
  velt=$CARGO_TARGET_DIR/release/velt
  rt=$CARGO_TARGET_DIR/release/libvelt_support.a
  build() { # <source> <out> [flags]
    local home
    home=$(mktemp -d "$work/home.XXXXXX")
    VELT_STD=$tree/std VELT_HOME=$home VELT_BUILD_CACHE=off VELT_SUPPORT_LIB=$rt \
      "$velt" build --release "${@:3}" "$1" -o "$2" >/dev/null
  }
  build "$tree/bench/ops/matmul_index.velt" "$work/mm-$c"
  echo "$c matmul_index instr=$(instr "$work/mm-$c")"
  for key in rbtree btree dlist unionfind radix heap rtree hashmap skiplist; do
    build "$bench/$key/driver.velt" "$work/$key-$c" --cpu x86-64-v2
    echo "$c $key instr=$(instr "$work/$key-$c" all $((${n[$key]} / 20)) 1 0)"
  done
done
