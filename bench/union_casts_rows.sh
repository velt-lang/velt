#!/bin/bash
# Instruction counts (cachegrind) of base vs head for the union / cast / array-conversion changes
# of #5045, #5039 and #5046: programs that convert into unions with literal members, match on
# union and option places, assert union members, view arrays, and mutate object types that
# are wrapped into unions from variables (run rows, via
# bench/program_instr.sh), and the compiler checking and building a large program (velt only:
# cachegrind does not follow clang or the linker).
#
# usage: GIT_DIR=<repo> WORK=<dir> bench/union_casts_rows.sh <base-ref> <head-ref>
set -eu
base=$1
head=$2
: "${WORK:?set WORK to a work directory}"
here=$(cd "$(dirname "$0")" && pwd)
bash "$here/program_instr.sh" "$base" "$head" \
  bench/union_view/discriminant_reads.velt \
  bench/shapes.velt \
  bench/json/parse_object.velt \
  bench/json/any_write.velt \
  bench/typical/dispatch.velt \
  bench/typical/objects.velt \
  bench/typical/trees.velt \
  bench/typical/tokenize.velt \
  bench/typical/record.velt \
  bench/typical/wordcount.velt \
  bench/typical/graph.velt \
  bench/typical/grid.velt \
  bench/union_casts/mutable_records.velt

cg() { # velt's own instruction count of a command
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,
}
for ref in "$base" "$head"; do
  sha=$(git rev-parse "$ref^{commit}")
  dir="$WORK/$sha"
  prog="$dir/bench/compile/all_std.velt"
  echo "compile $ref check all_std $(cd "$dir" && VELT_STD="$dir/std" cg target/release/velt check "$prog")"
  echo "compile $ref build all_std $(cd "$dir" && VELT_STD="$dir/std" cg target/release/velt build --release "$prog" -o "$dir/all_std")"
done
