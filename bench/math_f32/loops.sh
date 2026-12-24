#!/usr/bin/env bash
# `Math` functions over an `f32[]`, two compilers beside C: ns a value, best of RUNS (default 7),
# the runs interleaved. The C is what clang makes of the same loop for the same CPU level.
#
#   bench/math_f32/loops.sh <base velt> <base std> <head velt> <head std>
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
. "$here/../pinned_zig.sh"
work=$(mktemp -d)
for side in base head; do
  VELT_STD=$2 VELT_HOME=$work/home-$side "$1" build --release "$here/loops.velt" -o "$work/$side"
  shift 2
done
cc=${CC:-clang}
"$cc" -O3 -march=x86-64-v2 -fno-math-errno -fno-trapping-math "$here/loops.c" -lm -o "$work/c"
for f in sqrt abs min max2 floor round sign exp log sin tanh; do
  for _ in $(seq "${RUNS:-7}"); do
    for side in base head c; do
      "$work/$side" "$f" "${TIMES:-5000}" | awk -v s="$side" '{ print s, $(NF - 1) }'
    done
  done | awk -v f="$f" '
    !($1 in best) || $2 < best[$1] { best[$1] = $2 }
    END { printf "%-6s base %7.3f  head %7.3f  C %7.3f\n", f, best["base"], best["head"], best["c"] }'
done
