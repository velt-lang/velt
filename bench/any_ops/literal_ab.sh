#!/usr/bin/env bash
# Instructions at two toolchains for #4045 (a copy of an `any` shares the object literal it
# holds): the run of the programs of the area, built `--release`, one thread, with the same
# output on both sides, and the build cost of hello and of bench/compile/scale/app.py's 10k-line
# application (`velt check`, a debug and a release `velt build`, a fresh VELT_HOME and the build
# caches off, the `velt` process only) with binary sizes. Linux, cachegrind.
#
#   bench/any_ops/literal_ab.sh BASE_VELT BASE_STD HEAD_VELT HEAD_STD WORK
#
# Prints one line per row: name, base, head, change.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
BV=$1 BS=$2 HV=$3 HS=$4 OUT=$5
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$OUT/src"
printf 'function main() {\n  console.log("hello");\n}\n' > "$OUT/src/hello.velt"
[ -f "$OUT/src/app10k/main.velt" ] || python3 "$ROOT/bench/compile/scale/app.py" 10000 "$OUT/src/app10k" > /dev/null
export VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off
instr() { grep -E "I +refs" "$1" | awk '{gsub(",","",$NF); print $NF}'; }
compile() { # velt std mode program tag
  local home="$OUT/home-$5" args=(check "$4")
  rm -rf "$home"; mkdir -p "$home"
  [ "$3" = debug ] && args=(build "$4" -o "$OUT/bin-$5")
  [ "$3" = release ] && args=(build --release "$4" -o "$OUT/bin-$5")
  VELT_HOME="$home" VELT_STD="$2" valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "$1" "${args[@]}" 2> "$OUT/cg-$5.txt" > /dev/null
  instr "$OUT/cg-$5.txt"
}
run() { # velt std program tag
  VELT_HOME="$OUT/home-run" VELT_STD="$2" "$1" build --release "$3" -o "$OUT/run-$4" > /dev/null 2>&1
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$OUT/run-$4" \
    > "$OUT/out-$4.txt" 2> "$OUT/cg-$4.txt"
  instr "$OUT/cg-$4.txt"
}
row() { printf "%s\t%s\t%s\t%s\n" "$1" "$2" "$3" "$(awk -v b="$2" -v h="$3" 'BEGIN{printf "%+.2f%%", (h-b)*100/b}')"; }
for p in bench/any_ops/literal_walk.velt bench/any_ops/literal_flat.velt bench/any_ops/hot.ts \
  bench/any_ops/cast_member.ts bench/any_ops/fn_props.velt bench/any_text/objects.ts \
  bench/any_text/mixed.ts bench/any_text/maps.ts bench/any_text/classes.ts; do
  n=$(basename "$p"); n=${n%.*}
  b=$(run "$BV" "$BS" "$ROOT/$p" "b-$n"); h=$(run "$HV" "$HS" "$ROOT/$p" "h-$n")
  cmp -s "$OUT/out-b-$n.txt" "$OUT/out-h-$n.txt" || echo "$n: output differs" >&2
  row "run $n" "$b" "$h"
done
for n in hello app10k; do
  p="$OUT/src/$n.velt"; [ "$n" = app10k ] && p="$OUT/src/app10k/main.velt"
  for m in check debug release; do
    row "$m $n" "$(compile "$BV" "$BS" $m "$p" "b-$n-$m")" "$(compile "$HV" "$HS" $m "$p" "h-$n-$m")"
    [ "$m" = check ] || row "size $m $n" "$(stat -c %s "$OUT/bin-b-$n-$m")" "$(stat -c %s "$OUT/bin-h-$n-$m")"
  done
done
