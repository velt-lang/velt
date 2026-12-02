#!/usr/bin/env bash
# Instructions (cachegrind) for a change to the compiler and std/encoding/json together (#4340):
# `velt check` and `velt build --release` of tests/golden/m1/hello.velt (the compiler alone:
# cachegrind doesn't follow clang or the linker), then the run of bench/json/any_write.velt (an
# `any` written as JSON) built by each side. Each side is a source tree with its release `velt`
# built (`cargo build --release -p veltc --bin velt -p velt_rt -p velt_rt_shared`), its own std
# and its own runtime. Linux only (valgrind).
#
#   bench/json/view_subclass_ab.sh BASE_TREE BASE_TARGET HEAD_TREE HEAD_TARGET WORK
set -euo pipefail
WORK=$5
mkdir -p "$WORK"
WORK=$(cd "$WORK" && pwd)
export VELT_BUILD_CACHE=off VELT_THREADS=1

# Instructions of the command, which runs once under cachegrind (no child processes followed).
ir() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,
}

for side in base head; do
  if [ "$side" = base ]; then tree=$1 target=$2; else tree=$3 target=$4; fi
  velt=$target/release/velt
  export VELT_STD=$tree/std
  hello=$WORK/hello-$side-$RANDOM.velt
  cp "$tree/tests/golden/m1/hello.velt" "$hello"
  printf 'run hello-check\t%s\t%s\n' "$side" "$(ir "$velt" check "$hello")"
  printf 'run hello-build\t%s\t%s\n' "$side" "$(ir "$velt" build --release "$hello" -o "$WORK/hello-$side")"
  "$velt" build --release "$tree/bench/json/any_write.velt" -o "$WORK/any_write-$side" >/dev/null
  out=$("$WORK/any_write-$side")
  printf 'run any_write\t%s\t%s\t%s\n' "$side" "$(ir "$WORK/any_write-$side")" "$out"
done
