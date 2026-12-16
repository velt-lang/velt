#!/bin/bash
# Instruction counts (cachegrind, release, VELT_THREADS=2) of two compilers for C calls in a
# program with a foreign loop: bench/foreign_loop_c_calls/calls (10M C calls, no module state
# between them) and bench/foreign_loop_c_calls/writes (2M C calls, each followed by a module-state
# write). Linux or macOS (`getpid` from the C library).
#
#   bench/foreign_loop_c_calls.sh <base velt> <head velt> <base std dir> <head std dir> [runs]
#
# Each compiler builds the programs with `--release` against its own std (std is read at compile
# time) and the release runtime of its target directory; `runs` counts per program (default 3).
# Needs valgrind.
set -eu
base=$1
head=$2
base_std=$(cd "$3" && pwd)
head_std=$(cd "$4" && pwd)
runs=${5:-3}
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)

refs() { # <program>: instruction count
  VELT_THREADS=2 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$1" 2>&1 >/dev/null |
    sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,
}

for p in calls writes; do
  for side in base head; do
    if [ $side = base ]; then velt=$base std=$base_std; else velt=$head std=$head_std; fi
    (cd "$here/foreign_loop_c_calls/$p" && VELT_STD="$std" "$velt" build --release -o "$work/$side-$p" >/dev/null)
  done
  for side in base head; do
    counts=""
    for _ in $(seq "$runs"); do counts="$counts $(refs "$work/$side-$p")"; done
    echo "$p $side:$counts"
  done
done
