#!/usr/bin/env bash
# Instruction counts (cachegrind, VELT_THREADS=1) of the inline `Promise.all` benchmarks built by
# two compilers that are already built (release `velt` and release runtime):
#
#   bench/async_join_rows.sh BASE_TREE BASE_TARGET HEAD_TREE HEAD_TARGET WORK_DIR [NAME...]
#
# A tree is a checkout (its std is used), a target its CARGO_TARGET_DIR. The programs are
# bench/async/NAME.velt of this script's own checkout, so a benchmark the base doesn't have yet is
# measured on both sides. Prints one `ROW name | base | head | change` line per program, and says
# when the outputs differ or a build linked a debug runtime. Needs valgrind.
set -euo pipefail
shopt -s inherit_errexit
if [ $# -lt 5 ]; then
  echo "usage: bench/async_join_rows.sh BASE_TREE BASE_TARGET HEAD_TREE HEAD_TARGET WORK_DIR [NAME...]" >&2
  exit 2
fi
ROOT=$(cd "$(dirname "$0")/.." && pwd)
base_tree=$1 base_target=$2 head_tree=$3 head_target=$4
mkdir -p "$5"
WORK=$(cd "$5" && pwd)
shift 5
if [ $# -eq 0 ]; then
  set -- inline_all_settled inline_all_handler inline_all_await_element inline_all_await_rejecting \
    inline_all_await_closure inline_all_await_handler inline_all_yields \
    inline_all_yields_twice fanout_all_throwing
fi
export VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off VELT_THREADS=1

# count <side> <tree> <target> <name>: builds and runs the program, its count on stdout.
count() {
  local exe=$WORK/$4-$1
  VELT_STD="$2/std" "$3/release/velt" build --release "$ROOT/bench/async/$4.velt" -o "$exe" \
    > "$exe.build" 2>&1 || { echo "$4 ($1): the build failed, see $exe.build" >&2; exit 1; }
  if grep -q "debug build of the runtime\|is a debug build" "$exe.build"; then
    echo "$4 ($1): linked a debug build of the runtime" >&2
  fi
  valgrind --tool=cachegrind --cache-sim=no --log-file="$exe.vg" \
    --cachegrind-out-file="$exe.cg" "$exe" > "$exe.out" 2>&1 || {
    echo "$4 ($1): the run failed, see $exe.out and $exe.vg" >&2
    exit 1
  }
  awk '$1 == "summary:" { print $2 }' "$exe.cg"
}

for name in "$@"; do
  b=$(count base "$base_tree" "$base_target" "$name")
  h=$(count head "$head_tree" "$head_target" "$name")
  cmp -s "$WORK/$name-base.out" "$WORK/$name-head.out" || echo "$name: the outputs differ" >&2
  echo "ROW $name | $b | $h | $(awk -v b="$b" -v h="$h" 'BEGIN { printf "%+.2f%%", (h - b) * 100 / b }')"
done
