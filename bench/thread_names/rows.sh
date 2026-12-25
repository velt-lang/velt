#!/bin/bash
# Rows of #5082 on Linux: instructions (cachegrind, every thread) of bench/thread_names/start.velt
# built against the base's std and the head's, with one compiler (std is read at compile time).
# Usage: rows.sh <velt> <base std> <head std> [runs]. VELT_RESCUE=0: no monitor rescues, so the
# counts don't depend on how the OS schedules the threads; with 1 and 4 workers.
set -e
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
VELT=$1
BASE_STD=$2
HEAD_STD=$3
RUNS=${4:-3}
HERE=$(cd "$(dirname "$0")" && pwd)
WORK=$(mktemp -d)
# The programs, their build homes and cachegrind's output go when the script ends, however it ends.
trap 'rm -rf "$WORK"' EXIT
for side in base head; do
  std=$BASE_STD
  [ "$side" = head ] && std=$HEAD_STD
  VELT_HOME=$WORK/home-$side VELT_STD=$std "$VELT" build --release "$HERE/start.velt" -o "$WORK/start-$side"
done
for threads in 1 4; do
  for r in $(seq "$RUNS"); do
    for side in base head; do
      VELT_THREADS=$threads VELT_RESCUE=0 valgrind --tool=cachegrind --cache-sim=no \
        --cachegrind-out-file=/dev/null "$WORK/start-$side" > "$WORK/out" 2> "$WORK/cg"
      ir=$(grep -E "I\s+refs" "$WORK/cg" | awk '{print $NF}' | tr -d ,)
      echo "threads=$threads run=$r $side $ir $(cat "$WORK/out")"
    done
  done
done
