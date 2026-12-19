#!/bin/bash
# Instruction counts (cachegrind) of base vs head for std's report of unclaimed rejections and the
# uncaught exit (#3272): programs whose promises reject and are claimed, listed on their task
# first or not, converted ones, and async programs without rejections (run rows, via
# bench/program_instr.sh), and the compiler checking and building a large program (velt only).
#
# usage: GIT_DIR=<repo> WORK=<dir> bench/unhandled_exit_rows.sh <base-ref> <head-ref>
set -eu
base=$1
head=$2
: "${WORK:?set WORK to a work directory}"
here=$(cd "$(dirname "$0")" && pwd)
bash "$here/program_instr.sh" "$base" "$head" \
  bench/async/rejections_claimed_late.velt \
  bench/async/fanout_all_throwing.velt \
  bench/async/inline_all_await_rejecting.velt \
  bench/async/all_converted_first.velt \
  bench/async/race_converted_ok.velt \
  bench/async/promise_settle.velt \
  bench/async/await_chain.velt \
  bench/async/timers_fire.velt \
  bench/async/spawn_many.velt

cg() { # velt's own instruction count of a command
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,
}
for ref in "$base" "$head"; do
  sha=$(git rev-parse "$ref^{commit}")
  dir="$WORK/$sha"
  prog="$dir/bench/compile/all_std.velt"
  echo "compile $ref check all_std $(cd "$dir" && VELT_STD="$dir/std" cg target/release/velt check "$prog")"
done
