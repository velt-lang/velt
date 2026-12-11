#!/usr/bin/env bash
# contended_echo.velt next to busy processes (Linux): builds it with VELT (default: velt on PATH;
# VELT_STD as the caller sets it), then runs it on CPUs 0-1 beside HOGS busy loops pinned there
# too, at VELT_THREADS 2 and 4, without and with the worker that waits for every worker's I/O
# (VELT_SCHED_LEAD 0 and 1), REPS times each in turn. The busy loops are this script's children,
# killed by their PIDs when it ends.
#
#   bench/async/scheduler/contended_echo.sh [hogs=8] [reps=3]
set -euo pipefail
HOGS=${1:-8}
REPS=${2:-3}
HERE=$(cd "$(dirname "$0")" && pwd)
VELT=${VELT:-velt}
OUT=$(mktemp -d)
"$VELT" build --release "$HERE/contended_echo.velt" -o "$OUT/contended_echo" > "$OUT/build.log" 2>&1 ||
  { cat "$OUT/build.log"; exit 1; }
pids=()
trap '[ ${#pids[@]} -gt 0 ] && kill "${pids[@]}" 2>/dev/null; true' EXIT
for _ in $(seq 1 "$HOGS"); do
  taskset -c 0-1 perl -e '1 while 1' &
  pids+=($!)
done
for threads in 2 4; do
  for _ in $(seq 1 "$REPS"); do
    for lead in 0 1; do
      out=$(VELT_THREADS=$threads VELT_SCHED_LEAD=$lead timeout -k 5 600 \
        taskset -c 0-1 "$OUT/contended_echo" | tail -1)
      echo "busy loops $HOGS, VELT_THREADS=$threads, VELT_SCHED_LEAD=$lead: $out"
    done
  done
done
