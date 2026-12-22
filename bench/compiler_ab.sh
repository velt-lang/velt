#!/usr/bin/env bash
# Two compilers on one std: which bench programs' VIR differs, and the instructions (cachegrind
# `I refs`) of the programs named, base and head interleaved. For a compiler-only change: std is
# read at compile time, so both sides compile the same std (`VELT_STD`, default this checkout's).
# Usage: bench/compiler_ab.sh <base velt> <head velt> [runs] [program.velt ...]
#   With no programs: the VIR of every bench/*.velt, bench/*/*.velt and bench/*/*/*.velt, each
#   differing file with its `schedStart` calls on each side. Programs are relative to bench/.
# Needs valgrind for the instruction rows. Only stops what it started.
set -uo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/pinned_zig.sh"

HERE="$(cd "$(dirname "$0")" && pwd)"
BASE=$1 HEAD=$2 RUNS=${3:-2}
shift $(($# < 3 ? $# : 3))
export VELT_STD=${VELT_STD:-$HERE/../std} VELT_PREBUILT_HOOKS=0
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
trap 'exit 143' INT TERM
cd "$HERE"

side() { # base|head: that side's compiler
  if [ "$1" = head ]; then echo "$HEAD"; else echo "$BASE"; fi
}

if [ $# -eq 0 ]; then
  same=0 diff=0 fail=0
  for f in $(ls ./*.velt ./*/*.velt ./*/*/*.velt 2>/dev/null | grep -v "/_"); do
    for s in base head; do
      VELT_HOME="$WORK/home-$s" timeout 300 "$(side $s)" build --release --emit=vir "$f" \
        >"$WORK/vir-$s" 2>/dev/null
      echo $? >"$WORK/exit-$s"
    done
    a=$(cat "$WORK/exit-base") b=$(cat "$WORK/exit-head")
    if [ "$a" != 0 ] || [ "$b" != 0 ]; then
      [ "$a" != "$b" ] && { echo "EXIT $f base $a head $b"; fail=$((fail + 1)); }
      continue
    fi
    if cmp -s "$WORK/vir-base" "$WORK/vir-head"; then
      same=$((same + 1))
    else
      diff=$((diff + 1))
      echo "DIFF $f schedStart calls base $(grep -c 'call .*schedStart(' "$WORK/vir-base")" \
        "head $(grep -c 'call .*schedStart(' "$WORK/vir-head")"
    fi
  done
  echo "same $same diff $diff exit-mismatch $fail"
  exit 0
fi

for f in "$@"; do
  for s in base head; do
    VELT_HOME="$WORK/home-$s" "$(side $s)" build --release "$f" -o "$WORK/prog-$s" \
      >/dev/null 2>"$WORK/build-$s" || { cat "$WORK/build-$s"; exit 1; }
  done
  for r in $(seq "$RUNS"); do
    line="$f run$r"
    for s in base head; do
      VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
        "$WORK/prog-$s" >/dev/null 2>"$WORK/cg-$s"
      i=$(grep -oE "I\s+refs:\s+[0-9,]+" "$WORK/cg-$s" | tr -d ', ' | sed 's/Irefs://')
      line="$line $s=$i"
    done
    echo "$line"
  done
done
