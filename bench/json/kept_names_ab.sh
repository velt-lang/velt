#!/usr/bin/env bash
# Instructions of the rows a change to the keys an object keeps beyond its type touches: the std of
# BASE_TREE against this tree's, built by one release `velt` (std is read at compile time), no build
# cache. Rows: bench/json/kept_names.velt, the rows named in ROWS (by default those of a few names:
# converting, spreading, writing, reading and deleting), and the writers of an `any` that no such
# object reaches: bench/json/any_write and stringify. Then the size of the release program of any_write, which
# only writes an `any`. Linux: cachegrind (one run); macOS: instructions retired
# (`/usr/bin/time -l`), median of RUNS runs, base and head interleaved, VELT_THREADS=1. Set
# VELT_SUPPORT_LIB to a release runtime. To compare two compilers too, give the base's as BASE_VELT.
#
#   bench/json/kept_names_ab.sh VELT BASE_TREE WORKDIR [RUNS] [BASE_VELT]
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
. "$ROOT/bench/pinned_zig.sh"
VELT=$1
BASE_TREE=$(cd "$2" && pwd)
WORK=$3
RUNS=${4:-5}
BASE_VELT=${5:-$VELT}
mkdir -p "$WORK"
WORK=$(cd "$WORK" && pwd)
export VELT_BUILD_CACHE=off VELT_THREADS=1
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
# built <program> <side>: the release program of that side, each side with a home of its own.
built() {
  local tree=$ROOT velt=$VELT
  if [ "$2" = base ]; then
    tree=$BASE_TREE velt=$BASE_VELT
  fi
  VELT_HOME=$WORK/home-$2 VELT_STD=$tree/std "$velt" build --release "$ROOT/bench/json/$1.velt" \
    -o "$WORK/$1-$2" 2>"$WORK/$1-$2.log" >/dev/null
  if grep -q "debug build of the runtime\|pinned zig" "$WORK/$1-$2.log"; then
    echo "$0: $1 ($2): the build warns, see $WORK/$1-$2.log" >&2
    exit 1
  fi
}
# row <program> [argument]: both sides' instructions and what the program prints.
row() {
  for side in base head; do
    : >"$WORK/$1-$side.n"
  done
  for _ in $(seq "$runs"); do
    for side in base head; do
      instrs "$WORK/$1-$side" ${2:+"$2"} >>"$WORK/$1-$side.n"
    done
  done
  for side in base head; do
    printf 'run %s %s\t%s\t%s\t%s\n' "$1" "${2:-}" "$side" "$(median <"$WORK/$1-$side.n")" \
      "$("$WORK/$1-$side" ${2:+"$2"} | head -c 60)"
  done
}
for b in kept_names any_write stringify; do
  for side in base head; do
    built $b $side
  done
done
for r in ${ROWS:-convert_3 spread_3 spread_30 write_3 write_12 write_30 read_3 read_30 delete_3}; do
  row kept_names "$r"
done
row any_write
row stringify
for side in base head; do
  printf 'size any_write\t%s\t%s bytes\n' "$side" "$(wc -c <"$WORK/any_write-$side" | tr -d ' ')"
done
