#!/usr/bin/env bash
# Cleanup pads (#2979) on Linux: base against head by instructions (cachegrind `I refs`), debug and
# `--release`, and the LLVM IR of programs that don't catch, which a change to the pads must leave
# as it is (string constants' names hash the paths they hold, so they are normalized first).
#
#   bench/unwind_pads_cg.sh <base velt> <base checkout> <head velt> <head checkout> \
#       [--ir <program>...] [--cg <program>...]
#
# Programs are paths inside the checkouts; each side builds its own copy with its own std. $OUT is
# the work directory (default a new temporary one).
set -uo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/pinned_zig.sh"
bv=$1 bt=$2 hv=$3 ht=$4
shift 4
OUT=${OUT:-$(mktemp -d)}
mkdir -p "$OUT"
export VELT_PREBUILT_HOOKS=0
side_velt() { [ "$1" = base ] && echo "$bv" || echo "$hv"; }
side_tree() { [ "$1" = base ] && echo "$bt" || echo "$ht"; }
build() { # side program out flags...
  local side=$1 p=$2 out=$3
  shift 3
  VELT_STD=$(side_tree $side)/std VELT_HOME=$OUT/home-$side "$(side_velt $side)" build "$@" "$(side_tree $side)/$p" -o "$out" > "$out.log" 2>&1
}
what=
for arg in "$@"; do
  case $arg in --ir | --cg) what=$arg; continue ;; esac
  n=$(basename "$arg" .velt)
  if [ "$what" = --ir ]; then
    for side in base head; do
      tree=$(side_tree $side)
      VELT_STD=$tree/std VELT_HOME=$OUT/home-$side "$(side_velt $side)" build --release --emit=llvm "$tree/$arg" 2> "$OUT/$n-$side.ll.log" |
        sed -e "s#$tree#TREE#g" -e 's/@\.s\.[0-9a-f]*/@.s.X/g' | sort > "$OUT/$n-$side.ll"
    done
    cmp -s "$OUT/$n-base.ll" "$OUT/$n-head.ll" && echo "$n: identical IR" || echo "$n: IR differs"
    continue
  fi
  for mode in debug release; do
    flag=
    [ $mode = release ] && flag=--release
    for side in base head; do
      build $side "$arg" "$OUT/$n-$mode-$side" $flag || { echo "$n $mode: $side build failed"; continue 2; }
      valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$OUT/$n-$mode-$side" \
        > "$OUT/$n-$mode-$side.stdout" 2> "$OUT/$n-$mode-$side.cg"
    done
    b=$(grep -oE 'I\s+refs:\s+[0-9,]+' "$OUT/$n-$mode-base.cg" | grep -oE '[0-9,]+$' | tr -d ,)
    h=$(grep -oE 'I\s+refs:\s+[0-9,]+' "$OUT/$n-$mode-head.cg" | grep -oE '[0-9,]+$' | tr -d ,)
    same=differs
    cmp -s "$OUT/$n-$mode-base.stdout" "$OUT/$n-$mode-head.stdout" && same=same
    awk -v n="$n $mode" -v b="$b" -v h="$h" -v o="$same" \
      'BEGIN { printf "%s: %d -> %d instructions (%+.3f%%), output %s\n", n, b, h, (h - b) * 100 / b, o }'
  done
done
