#!/usr/bin/env bash
# Instructions per access of a `workers.process` module's state from the workers' handlers
# (#5224), base against head: (cachegrind `I refs` at n=200,000 - at n=20,000) / (180,000 *
# workers), at VELT_THREADS=1 and 4, each side's program built with its own compiler and std.
# Usage: bench/workers/process_state/run.sh <base velt> <base std> <head velt> <head std> [runs]
# A base without `workers.process` keeps the counter per worker: its row is the cost of a worker's
# own copy, the head's the cost of the shared one under the module lock.
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
RUNS=${5:-3}
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
build() { # side velt std
  mkdir -p "$WORK/$1"
  cp "$HERE/package.velt" "$HERE/_counter.velt" "$HERE/probe.velt" "$WORK/$1/"
  (cd "$WORK/$1" && VELT_STD="$3" "$2" build --release probe.velt -o "$WORK/probe-$1") >/dev/null 2>"$WORK/build-$1" ||
    { cat "$WORK/build-$1"; exit 1; }
}
refs() { # exe threads n
  VELT_THREADS=$2 valgrind --vgdb=no --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    "$1" "$3" 2>&1 >/dev/null | grep -oE "I\s+refs:\s+[0-9,]+" | tr -d ', ' | sed 's/Irefs://'
}
build base "$1" "$2"
build head "$3" "$4"
for t in 1 4; do
  for r in $(seq "$RUNS"); do
    for side in base head; do
      a=$(refs "$WORK/probe-$side" $t 20000)
      b=$(refs "$WORK/probe-$side" $t 200000)
      echo "threads=$t run$r $side $(( (b - a) / (180000 * t) ))"
    done
  done
done
