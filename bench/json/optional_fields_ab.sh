#!/usr/bin/env bash
# Instructions (cachegrind) of each row of bench/json/optional_fields.velt with the std of BASE_STD
# and of this tree, built by one release `velt` (std is read at compile time) with `--release`, no
# build cache. Prints `<row> <base> <head> <change>`, and fails when the two print different text.
# Linux only (valgrind).
#
#   bench/json/optional_fields_ab.sh VELT BASE_STD WORKDIR
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
VELT=$1
BASE=$2
WORK=$3
mkdir -p "$WORK"
export VELT_BUILD_CACHE=off VELT_THREADS=1
for side in base head; do
  std=$ROOT/std
  [ "$side" = base ] && std=$BASE
  VELT_STD=$std "$VELT" build --release "$ROOT/bench/json/optional_fields.velt" -o "$WORK/$side" 2>"$WORK/$side.log" >&2 ||
    { tail -5 "$WORK/$side.log" >&2; exit 1; }
done
# count <side> <row>: its instructions; its output goes to a file.
count() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$WORK/$1" "$2" 2>&1 >"$WORK/$1.out" |
    sed -n 's/.*I *refs: *\([0-9,]*\).*/\1/p' | tr -d ,
}
for row in write_parsed write_literal round absent reversed one_absent present integers; do
  a=$(count base "$row")
  b=$(count head "$row")
  cmp "$WORK/base.out" "$WORK/head.out"
  awk -v r="$row" -v a="$a" -v b="$b" 'BEGIN { printf "%-14s %12d %12d %+.1f%%\n", r, a, b, (b - a) * 100 / a }'
done
