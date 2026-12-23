#!/usr/bin/env bash
# Instructions (cachegrind) of the async rows a scheduler change in std touches, with one compiler
# and two std trees (a std-only change: std is read at compile time): each program built `--release` against each tree's std
# (a fresh VELT_HOME, the build cache off) and run with one thread. Linux only (valgrind).
#
#   bench/async/std_ab.sh VELT BASE_STD HEAD_STD WORK
#
# ROWS="a b" picks rows; HANDOVER=1 hands one promise over first in each row's `main`. Prints `row<TAB>base<TAB>head<TAB>change` per row, and `DIFF` when the outputs differ.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
VELT=$1 BS=$2 HS=$3 WORK=$4
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$WORK"
instr() {
  VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$1" \
    2>&1 >"$2" | sed -n 's/.*I *refs: *//p' | tr -d ,
}
ROWS=${ROWS:-fanout_all all_small_stored all_started spawn_many promise_settle await_chain chan_wake
  timers race_small pingpong_pinned pingpong_colocated}
# HANDOVER=1: each row's `main` first hands one promise to another task, which settles at once
# (a program that hands promises over: sched_turn_work.velt, #4147).
hand() {
  if [ "${HANDOVER:-0}" = 1 ]; then
    printf '%s\n' 'async function holdOne(q: Promise<i64>): Promise<i64> { return await q; }' \
      'async function oneValue(): Promise<i64> { return 1; }' >"$WORK/$1.velt"
    sed 's/^async function main() {$/&\n  const handedOne: i64 = await spawn(holdOne(oneValue()));/' \
      "$ROOT/bench/async/$1.velt" >>"$WORK/$1.velt"
    grep -q handedOne "$WORK/$1.velt" || { echo "no main in $1" >&2; exit 1; }
    echo "$WORK/$1.velt"
  else
    echo "$ROOT/bench/async/$1.velt"
  fi
}
for row in $ROWS; do
  vals=()
  src=$(hand "$row")
  for side in base head; do
    std=$BS
    [ "$side" = head ] && std=$HS
    home=$(mktemp -d "$WORK/home.XXXXXX")
    VELT_HOME="$home" VELT_STD="$std" VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off \
      "$VELT" build --release "$src" -o "$WORK/$side-$row" >/dev/null 2>&1
    rm -rf "$home"
    vals+=("$(instr "$WORK/$side-$row" "$WORK/$side-$row.out")")
  done
  same=""
  cmp -s "$WORK/base-$row.out" "$WORK/head-$row.out" || same="	DIFF"
  awk -v r="$row" -v b="${vals[0]}" -v h="${vals[1]}" -v s="$same" \
    'BEGIN { printf "%s\t%s\t%s\t%+.2f%%%s\n", r, b, h, (h - b) * 100 / b, s }'
done
