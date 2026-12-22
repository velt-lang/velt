#!/usr/bin/env bash
# Instructions at two toolchains for the live `Map` / `Set` iterators (#3842): `velt build`
# (debug) of hello and of the 10k-line application of bench/compile/scale/app.py (the `velt`
# process only, VELT_THREADS=1, a fresh VELT_HOME, the build caches off), and the `--release`
# programs of the map and set rows, run under cachegrind. Linux.
#
#   bench/iter/map_iterators_ab.sh BASE_VELT BASE_STD HEAD_VELT HEAD_STD WORK [rows...]
#
# Rows are paths of programs under the repository (default: the map and set rows below). Set
# VELT_SUPPORT_LIB to a release runtime when the toolchains' target dirs have none. Prints one line per
# row: name, base, head, delta. Needs: valgrind, python3.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
BV=$1 BS=$2 HV=$3 HS=$4 OUT=$5
shift 5
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
ROWS=("$@")
if [ ${#ROWS[@]} -eq 0 ]; then
  ROWS=(bench/iter/map_iterators.velt bench/set_algebra.velt bench/hashmap.velt
    bench/structs/ab/bfs.velt bench/stdport/map_get_utf8.velt bench/stdport/transfer_graph.velt)
fi
mkdir -p "$OUT/src"
printf 'function main() {\n  console.log("hello");\n}\n' > "$OUT/src/hello.velt"
[ -f "$OUT/src/app10k/main.velt" ] || python3 "$ROOT/bench/compile/scale/app.py" 10000 "$OUT/src/app10k" >/dev/null
export VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off
instr() { # cachegrind output file
  grep -E "I +refs" "$1" | awk '{gsub(",","",$NF); print $NF}'
}
build_count() { # velt std program tag
  local home="$OUT/home-$4"; mkdir -p "$home"
  VELT_HOME="$home" VELT_STD="$2" valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "$1" build "$3" -o "$OUT/bin-$4" 2> "$OUT/cg-$4.txt" >/dev/null
  instr "$OUT/cg-$4.txt"
}
run_count() { # velt std program tag
  local home="$OUT/home-$4"; mkdir -p "$home"
  VELT_HOME="$home" VELT_STD="$2" "$1" build --release "$3" -o "$OUT/run-$4" >/dev/null 2>&1
  (cd "$ROOT" && valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    "$OUT/run-$4" 2> "$OUT/cg-$4.txt" > "$OUT/out-$4.txt")
  instr "$OUT/cg-$4.txt"
}
row() { # name base head
  printf "%s\t%s\t%s\t%s\n" "$1" "$2" "$3" \
    "$(awk -v b="$2" -v h="$3" 'BEGIN{printf "%+.2f%%", (h-b)*100/b}')"
}
printf "row\tbase\thead\tdelta\n"
for n in hello app10k; do
  p="$OUT/src/$n.velt"; [ "$n" = app10k ] && p="$OUT/src/app10k/main.velt"
  row "build $n" "$(build_count "$BV" "$BS" "$p" "b-$n")" "$(build_count "$HV" "$HS" "$p" "h-$n")"
done
for r in "${ROWS[@]}"; do
  t=$(basename "$r" .velt)
  b=$(run_count "$BV" "$BS" "$ROOT/$r" "b-$t")
  h=$(run_count "$HV" "$HS" "$ROOT/$r" "h-$t")
  cmp -s "$OUT/out-b-$t.txt" "$OUT/out-h-$t.txt" || echo "warning: $t prints differently" >&2
  row "$t" "$b" "$h"
done
