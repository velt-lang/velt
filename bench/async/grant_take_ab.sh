#!/usr/bin/env bash
# Instruction counts (cachegrind) of the scheduler's timer and wake rows for a std-only change,
# base std against head std, with one compiler that is already built (release `velt` and release
# runtime):
#
#   bench/async/grant_take_ab.sh VELT BASE_TREE HEAD_TREE WORK_DIR
#
# VELT is the release `velt`; a tree is a checkout whose std the programs are built with. The
# programs are BASE_TREE's. Each row runs once at VELT_THREADS=1 and three times at
# VELT_THREADS=4 (the minimum: several workers take the timer order's lock, and their counts vary
# a little from run to run). Prints `ROW name t=N | base | head | change` lines. Needs valgrind.
set -uo pipefail
if [ $# -ne 4 ]; then
  echo "usage: bench/async/grant_take_ab.sh VELT BASE_TREE HEAD_TREE WORK_DIR" >&2
  exit 2
fi
velt=$1 base=$2 head=$3
mkdir -p "$4"
work=$(cd "$4" && pwd)
export VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off VELT_PREBUILT_HOOKS=0
rows="timers timers_fire timers_fire_phases timers_due_in_promise timers_due_join
  timers_due_reversed timers_due_stored timer_await timer_await_top yield_timer yield_timer3
  scheduler/timers_churn_yield pingpong_pinned chan_wake spawn_many hello"

# count <side> <tree> <file> <threads>: builds and runs the program, its count on stdout.
count() {
  local exe n=1 best=0 i c
  exe=$work/$(basename "$3" .velt)-t$4-$1
  VELT_STD="$2/std" "$velt" build --release "$3" -o "$exe" > "$exe.build" 2>&1 || {
    echo "$3 ($1): the build failed, see $exe.build" >&2
    return
  }
  if grep -q "debug build of the runtime\|is a debug build" "$exe.build"; then
    echo "$3 ($1): linked a debug build of the runtime" >&2
  fi
  [ "$4" -gt 1 ] && n=3
  for ((i = 0; i < n; i++)); do
    VELT_THREADS=$4 timeout 600 setsid valgrind --tool=cachegrind --cache-sim=no \
      --log-file="$exe.vg" --cachegrind-out-file="$exe.cg" "$exe" > "$exe.out" 2>&1 ||
      echo "$3 ($1, $4 threads): the run failed, see $exe.out" >&2
    c=$(awk '$1 == "summary:" { print $2 }' "$exe.cg")
    if [ -n "$c" ] && { [ "$best" -eq 0 ] || [ "$c" -lt "$best" ]; }; then best=$c; fi
  done
  echo "$best"
}

for t in 1 4; do
  for r in $rows; do
    f=$base/bench/async/$r.velt
    [ "$r" = hello ] && f=$base/tests/golden/m1/hello.velt
    b=$(count base "$base" "$f" $t)
    h=$(count head "$head" "$f" $t)
    echo "ROW $r t=$t | $b | $h | $(awk -v b="$b" -v h="$h" 'BEGIN { if (b > 0) printf "%+.2f%%", (h - b) * 100 / b }')"
  done
done
