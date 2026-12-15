#!/usr/bin/env bash
# Instructions of the rows a change to the writer of per-object key orders touches (#4503): the
# std of BASE_TREE against this tree's, built by one release `velt` (std is read at compile time),
# no build cache. Run rows: bench/json/parse_stringify (half the objects in another order),
# parse_stringify_in_order (every object in declaration order), parse_object and stringify;
# compile row: the compiler process of `velt build --release` for parse_stringify. Linux:
# cachegrind (one run); macOS: instructions retired (`/usr/bin/time -l`), median of RUNS runs,
# base and head interleaved, VELT_THREADS=1. Set VELT_SUPPORT_LIB to a release runtime.
#
#   bench/json/key_order_ab.sh VELT BASE_TREE WORKDIR [RUNS]
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
VELT=$1
BASE_TREE=$(cd "$2" && pwd)
WORK=$3
RUNS=${4:-5}
mkdir -p "$WORK"
WORK=$(cd "$WORK" && pwd)
export VELT_BUILD_CACHE=off VELT_THREADS=1
ROWS="parse_stringify parse_stringify_in_order parse_object stringify"
# instrs <command...>: the instructions the command runs (its own output dropped).
instrs() {
  if [ "$(uname)" = Darwin ]; then
    /usr/bin/time -l "$@" 2>&1 >/dev/null | awk '/instructions retired/ {print $1}'
  else
    valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
      sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d , | head -1
  fi
}
median() {
  sort -n | awk '{a[NR] = $1} END {print a[int((NR + 1) / 2)]}'
}
runs=$RUNS
[ "$(uname)" = Darwin ] || runs=1
for b in $ROWS; do
  for side in base head; do
    tree=$ROOT
    [ "$side" = base ] && tree=$BASE_TREE
    VELT_STD=$tree/std "$VELT" build --release "$ROOT/bench/json/$b.velt" -o "$WORK/$b-$side" >/dev/null
    : >"$WORK/$b-$side.n"
  done
  for _ in $(seq "$runs"); do
    for side in base head; do
      instrs "$WORK/$b-$side" >>"$WORK/$b-$side.n"
    done
  done
  for side in base head; do
    printf 'run %s\t%s\t%s\t%s\n' "$b" "$side" "$(median <"$WORK/$b-$side.n")" \
      "$("$WORK/$b-$side" | head -c 60)"
  done
done
for side in base head; do
  tree=$ROOT
  [ "$side" = base ] && tree=$BASE_TREE
  : >"$WORK/compile-$side.n"
  for _ in $(seq "$runs"); do
    VELT_STD=$tree/std instrs "$VELT" build --release "$ROOT/bench/json/parse_stringify.velt" \
      -o "$WORK/c-$side-$RANDOM" >>"$WORK/compile-$side.n"
  done
  printf 'compile parse_stringify\t%s\t%s\n' "$side" "$(median <"$WORK/compile-$side.n")"
done
