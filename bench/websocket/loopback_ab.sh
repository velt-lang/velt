#!/usr/bin/env bash
# Instruction counts of bench/websocket/velt/loopback.velt built against two trees' std and
# packages/http-server with one compiler (both are read at compile time, so a change to them is
# measured with the same `velt`), by cachegrind (Linux):
#
#   bench/websocket/loopback_ab.sh VELT BASE_TREE HEAD_TREE WORK [RUNS]
#
# VELT is a release `velt` next to its release runtime (`cargo build --release -p veltc
# -p velt_support`): `velt build --release` must not warn that it links a debug build. A tree
# without the benchmark gets HEAD_TREE's copy. Runs alternate base and head, RUNS times each
# (default 3), on one worker (VELT_THREADS=1); each line is one run's instructions.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
if [ $# -lt 4 ]; then
  echo "usage: bench/websocket/loopback_ab.sh VELT BASE_TREE HEAD_TREE WORK [RUNS]" >&2
  exit 2
fi
VELT=$1
BASE=$2
HEAD=$3
WORK=$4
RUNS=${5:-3}
mkdir -p "$WORK"
PROGRAM=bench/websocket/velt/loopback.velt

for side in base head; do
  tree=$BASE
  [ "$side" = head ] && tree=$HEAD
  [ -f "$tree/$PROGRAM" ] || cp "$HEAD/$PROGRAM" "$tree/$PROGRAM"
  VELT_STD="$tree/std" VELT_HOME="$WORK/home-$side" \
    "$VELT" build --release "$tree/$PROGRAM" -o "$WORK/loopback-$side" > "$WORK/build-$side.log" 2>&1
  if grep -qi "debug build" "$WORK/build-$side.log"; then
    echo "$side: $(grep -i 'debug build' "$WORK/build-$side.log"): not measured" >&2
    exit 1
  fi
done

for run in $(seq 1 "$RUNS"); do
  for side in base head; do
    VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no \
      --cachegrind-out-file="$WORK/cg-$side-$run.out" "$WORK/loopback-$side" \
      > "$WORK/out-$side-$run.txt" 2> "$WORK/vg-$side-$run.txt"
    ir=$(grep -E 'I[[:space:]]+refs' "$WORK/vg-$side-$run.txt" | tr -d ',' | awk '{print $NF}')
    echo "$side run $run: $ir instructions ($(cat "$WORK/out-$side-$run.txt"))"
  done
done
