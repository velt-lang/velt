#!/usr/bin/env bash
# What numbers passed through `any` for integers cost (#5420, #5563, #5849; Linux, valgrind):
# instructions (cachegrind, VELT_THREADS=1) of this directory's programs, built --release by two
# compilers, each with its own std. The runtime library is taken from beside each compiler.
#
#   bench/any_int/rows.sh WORKDIR BASE_VELT BASE_STD HEAD_VELT HEAD_STD [PROGRAM.ts ...]
#
# `map_typed_i32.ts`, `push_number.ts`, `push_rows.ts`, `new_number.ts` and `write_typed_array.ts`
# are controls: nothing in them converts an `any` to an integer.
set -uo pipefail
[ $# -ge 5 ] || { echo "usage: bench/any_int/rows.sh WORKDIR BASE_VELT BASE_STD HEAD_VELT HEAD_STD [PROGRAM.ts ...]" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
. "$here/../pinned_zig.sh"
mkdir -p "$1"
W=$(cd "$1" && pwd)
base=("$2" "$3") head=("$4" "$5")
shift 5
[ $# -gt 0 ] || set -- $(cd "$here" && ls ./*.ts)
for p in "$@"; do
  n=$(basename "$p" .ts)
  for side in base head; do
    declare -n c=$side
    VELT_STD=${c[1]} VELT_HOME=$W/home-$side "${c[0]}" build --release --backend llvm \
      "$here/$n.ts" -o "$W/$n.$side" > "$W/$n.$side.log" 2>&1 || { tail -n 3 "$W/$n.$side.log"; exit 1; }
    VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file="$W/$n.$side.cg" \
      "$W/$n.$side" > "$W/$n.$side.txt" 2> "$W/$n.$side.vg"
  done
  cmp -s "$W/$n.base.txt" "$W/$n.head.txt" || echo "$n: the outputs differ"
  refs() { sed -n 's/.*I *refs: *\([0-9,]*\).*/\1/p' "$1" | tr -d ,; }
  awk -v n="$n" -v b="$(refs "$W/$n.base.vg")" -v h="$(refs "$W/$n.head.vg")" \
    'BEGIN { printf "%s base=%d head=%d change=%+.2f%%\n", n, b, h, (h - b) * 100 / b }'
done
