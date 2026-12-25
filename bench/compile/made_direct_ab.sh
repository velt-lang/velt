#!/usr/bin/env bash
# Instructions at two compilers for the inlining of calls a known vtable made direct
# (velt_opt/src/inline, `Budget::made_direct`: heap_sroa's devirt makes an object's drop call
# direct, and the next round inlines it without charging the budget). The build cost of hello and
# of the 10k-line application of bench/compile/scale/app.py (`velt check`, a debug `velt build`,
# a release `velt build`) with binary sizes, and the runs of the programs whose objects heap_sroa
# replaces (views made in a loop, bench/typed_array/page_cells, bench/pager, bench/jsx) with
# their binary sizes. Linux, cachegrind; build rows count the `velt` process only (the linker and
# clang are not followed), VELT_THREADS=1, a fresh VELT_HOME, the build caches off. Programs run
# built `--release`, one thread, and must print the same output on both sides. Both compilers
# use the same std and runtime (the change is the compiler's).
#
#   bench/compile/made_direct_ab.sh BASE_VELT HEAD_VELT STD RT WORK
#
# RT is a release velt_rt library. Prints one line per row: name, base, head, delta.
# Needs: valgrind, python3.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
BV=$1 HV=$2 STD=$3 RT=$4 OUT=$5
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$OUT/src"
cat > "$OUT/src/hello.velt" <<'V'
function main() {
  console.log("hello");
}
V
# heap_sroa_counted's views in a loop, run many times.
cat > "$OUT/src/views.velt" <<'V'
function sumViews(page: Uint8Array, cells: number): number {
  let s = 0;
  for (let i = 0; i < cells; i++) {
    const body = page.subarray(i, i + 8);
    const dv = new DataView(body.buffer, body.byteOffset, body.byteLength);
    s += body[0] + dv.getUint16(1) + body.length;
  }
  return s;
}

function main() {
  const page = new Uint8Array(64);
  for (let i = 0; i < 64; i++) {
    page[i] = (i * 7) & 0xff;
  }
  let t = 0;
  for (let r = 0; r < 200000; r++) {
    t += sumViews(page, 40 + (r & 7));
  }
  console.log(t);
}
V
[ -f "$OUT/src/app10k/main.velt" ] || python3 "$ROOT/bench/compile/scale/app.py" 10000 "$OUT/src/app10k" >/dev/null
export VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off VELT_STD="$STD" VELT_SUPPORT_LIB="$RT"
instr() { # file with cachegrind's summary
  grep -E "I +refs" "$1" | awk '{gsub(",","",$NF); print $NF}'
}
compile() { # velt mode program tag
  local home="$OUT/home-$4"
  rm -rf "$home"
  mkdir -p "$home"
  local args=(check "$3")
  [ "$2" = debug ] && args=(build "$3" -o "$OUT/bin-$4")
  [ "$2" = release ] && args=(build --release "$3" -o "$OUT/bin-$4")
  VELT_HOME="$home" valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "$1" "${args[@]}" 2> "$OUT/cg-$4.txt" >/dev/null
  instr "$OUT/cg-$4.txt"
}
run() { # velt program tag: builds it (release), runs it under cachegrind
  local exe="$OUT/run-$3"
  "$1" build --release "$2" -o "$exe" > /dev/null 2>&1
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    "$exe" > "$OUT/out-$3.txt" 2> "$OUT/cg-$3.txt"
  instr "$OUT/cg-$3.txt"
}
row() { # name base head
  printf "%s\t%s\t%s\t%s\n" "$1" "$2" "$3" \
    "$(awk -v b="$2" -v h="$3" 'BEGIN{printf "%+.2f%%", (h-b)*100/b}')"
}
printf "row\tbase\thead\tdelta\n"
for p in "$OUT/src/views.velt" "$ROOT"/bench/typed_array/page_cells/{bytes,dataview,flat,subarray}.velt \
  "$ROOT"/bench/pager/{pager,pager_noviews}.velt "$ROOT/bench/jsx/main.velt"; do
  n=$(basename "$(dirname "$p")")-$(basename "$p" .velt)
  b=$(run "$BV" "$p" "b-$n")
  h=$(run "$HV" "$p" "h-$n")
  cmp -s "$OUT/out-b-$n.txt" "$OUT/out-h-$n.txt" || echo "$n: output differs" >&2
  row "run $n" "$b" "$h"
  row "size $n" "$(wc -c < "$OUT/run-b-$n")" "$(wc -c < "$OUT/run-h-$n")"
done
for n in hello app10k; do
  p="$OUT/src/$n.velt"
  [ "$n" = app10k ] && p="$OUT/src/app10k/main.velt"
  for m in check debug release; do
    b=$(compile "$BV" $m "$p" "b-$n-$m")
    h=$(compile "$HV" $m "$p" "h-$n-$m")
    row "$m $n" "$b" "$h"
    if [ "$m" != check ]; then
      row "size $m $n" "$(wc -c < "$OUT/bin-b-$n-$m")" "$(wc -c < "$OUT/bin-h-$n-$m")"
    fi
  done
done
