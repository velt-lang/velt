#!/bin/bash
# Instruction counts (cachegrind) of two refs for the programs isolates (#5224 P1) may touch in a
# program that installs nothing: module state, the executor's polls and function properties, built
# with `--release` and run on one thread (idle workers would spin under cachegrind), and
# `velt check bench/compile/all_std.velt` (one thread). Each side has a build cache of its own;
# prebuilt hook objects are off on both sides, so neither side's build cache counts.
#
# usage: GIT_DIR=<repo> WORK=<dir> bench/isolate/p1_rows.sh <base-ref> <head-ref>
# Each ref is exported into $WORK/<sha> and built there (release) once. Needs valgrind.
set -eu
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
: "${WORK:?set WORK to a work directory}"
mkdir -p "$WORK"
export VELT_PREBUILT_HOOKS=0

build() {
  local sha
  sha=$(git rev-parse "$1^{commit}")
  if [ ! -x "$WORK/$sha/target/release/velt" ]; then
    mkdir -p "$WORK/$sha"
    git archive "$sha" | tar -x -C "$WORK/$sha"
    (cd "$WORK/$sha" && CARGO_TARGET_DIR="$WORK/$sha/target" cargo build --release -q -p veltc --bin velt &&
      CARGO_TARGET_DIR="$WORK/$sha/target" cargo build --release -q -p velt_support)
  fi
  echo "$sha"
}

refs() { # <command...>: instruction count
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,
}

PROGRAMS="proxy/proxy_signal proxy/proxy_tick_proxiable module_let async/await_chain async/chan_wake
  async/channel_pipeline async/all_small_stored isolate/fn_props_read"

for ref in "$1" "$2"; do
  sha=$(build "$ref")
  dir=$WORK/$sha
  for p in $PROGRAMS; do
    # The head's program on both sides, so a row measures the compiler and std only.
    src=$WORK/programs/$p.velt
    mkdir -p "$(dirname "$src")"
    [ -f "$src" ] || git show "$2:bench/$p.velt" > "$src"
    exe=$dir/$(basename $p)
    (cd "$dir" && VELT_HOME="$dir/vhome" VELT_STD="$dir/std" VELT_SUPPORT_LIB="$dir/target/release/libvelt_support.a" \
      "$dir/target/release/velt" build --release "$src" -o "$exe" > /dev/null)
    echo "$ref $(basename $p) instr=$(VELT_THREADS=1 refs "$exe")"
  done
  echo "$ref check_all_std instr=$(cd "$dir" && VELT_HOME="$dir/vhome" VELT_THREADS=1 \
    refs "$dir/target/release/velt" check bench/compile/all_std.velt)"
done
