#!/bin/bash
# What a compiler change costs at build time: per program, the instructions of
# `velt build --release` (macOS `/usr/bin/time -l`; CPU seconds elsewhere), the least of RUNS
# (default 3) interleaved builds, and the lines of its LLVM IR (`--emit llvm`), for two velt
# binaries with the same std and runtime. The build cache is off, and every build writes a new
# output file (an existing output of the same path can skip the link).
#
# usage: VELT_STD=<std> VELT_SUPPORT_LIB=<release libvelt_support.a> WORK=<dir> \
#   bench/build_cost_ab.sh <base velt> <head velt> <program.velt>...
# Prints `<program> build base=<n> head=<n> change=<%> ir base=<lines> head=<lines> change=<%>`.
set -eu
base=$1
head=$2
shift 2
: "${WORK:?set WORK to a work directory}"
RUNS=${RUNS:-3}
mkdir -p "$WORK"
export VELT_BUILD_CACHE=off

# cost <velt> <program> <n>: instructions (or CPU seconds) of one release build.
cost() {
  local out=$WORK/build-$3
  if [[ $(uname) == Darwin ]]; then
    /usr/bin/time -l "$1" build --release "$2" -o "$out" 2>&1 >/dev/null |
      awk '/instructions retired/ { print $1 }'
  else
    { /usr/bin/time -f '%U %S' "$1" build --release "$2" -o "$out" >/dev/null; } 2>&1 |
      tail -1 | awk '{ print $1 + $2 }'
  fi
}

pct() { awk -v a="$1" -v b="$2" 'BEGIN { if (a > 0) printf "%+.1f%%", (b - a) * 100 / a }'; }

n=0
for prog in "$@"; do
  best_b=
  best_h=
  for _ in $(seq 1 "$RUNS"); do
    n=$((n + 1))
    b=$(cost "$base" "$prog" "$n-b")
    h=$(cost "$head" "$prog" "$n-h")
    [[ -z $best_b ]] || awk -v a="$b" -v c="$best_b" 'BEGIN { exit !(a < c) }' && best_b=$b
    [[ -z $best_h ]] || awk -v a="$h" -v c="$best_h" 'BEGIN { exit !(a < c) }' && best_h=$h
  done
  ir_b=$("$base" build --release --emit llvm "$prog" | wc -l | tr -d ' ')
  ir_h=$("$head" build --release --emit llvm "$prog" | wc -l | tr -d ' ')
  echo "$prog build base=$best_b head=$best_h change=$(pct "$best_b" "$best_h")" \
    "ir base=$ir_b head=$ir_h change=$(pct "$ir_b" "$ir_h")"
done
