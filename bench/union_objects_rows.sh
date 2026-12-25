#!/usr/bin/env bash
# Instructions (cachegrind) and time (best of 15) of union_objects.velt's rows (#5379), for one
# built tree.
#
#   bench/union_objects_rows.sh <label> <tree> <velt binary>
#
# Prints `<label> <row> instr=<n> ms=<best>` per row. Run it for base and head on one machine,
# each with its release compiler and release runtime, and compare.
set -eu
label=$1
tree=$(cd "$2" && pwd)
velt=$3
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export VELT_STD="$tree/std" VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off
"$velt" build --release "$here/union_objects.velt" -o "$work/p" >&2
export VELT_THREADS=1
for row in hit cross miss plain map mapcross; do
  instr=$(valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    "$work/p" "$row" 2>&1 >/dev/null | sed -n 's/.*I *refs: *//p' | tr -d ,)
  best=999999999999
  for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
    a=$(date +%s%N)
    "$work/p" "$row" >/dev/null
    b=$(date +%s%N)
    [ $((b - a)) -lt "$best" ] && best=$((b - a))
  done
  echo "$label $row instr=$instr ms=$((best / 10000))e-2"
done
