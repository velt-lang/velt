#!/usr/bin/env bash
# Instructions at two toolchains for `Buffer.alloc` (std/lang/bytes/raw.velt, #2196 track K S1:
# `arrayZeroed` in place of the runtime's `velt_rt_bytes_zeroed`; above 1 MiB, std's
# `heapAllocZeroed` in a build with the heap hooks): the run
# of bench/stdport/bytes_alloc.velt and of its small and large sizes apart, and the build cost of
# hello and of the 10k-line application of bench/compile/scale/app.py (`velt check`, a debug
# `velt build`, a release `velt build`) with binary sizes. Linux, cachegrind; build rows count the
# `velt` process only (the linker and clang are not followed), VELT_THREADS=1, a fresh VELT_HOME,
# the build caches off. Programs run built `--release`, one thread, and must print the same output
# on both sides. Each side links its own runtime (the base's std calls `velt_rt_bytes_zeroed`):
# a release one, so release builds allocate through std's heap hooks.
#
#   bench/compile/bytes_zeroed_ab.sh BASE_VELT BASE_STD BASE_RT HEAD_VELT HEAD_STD HEAD_RT WORK
#
# Prints one line per row: name, base, head, delta. Needs: valgrind, python3.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
BV=$1 BS=$2 BR=$3 HV=$4 HS=$5 HR=$6 OUT=$7
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$OUT/src"
cat > "$OUT/src/hello.velt" <<'V'
function main() {
  console.log("hello");
}
V
cat > "$OUT/src/alloc_small.velt" <<'V'
function main() {
  let total: i64 = 0;
  for (let round: usize = 0; round < 2000000; round++) {
    const b = Buffer.alloc(16);
    b[round % 16] = 1;
    total += b[(round + 1) % 16] as i64;
  }
  console.log(total);
}
V
cat > "$OUT/src/alloc_large.velt" <<'V'
function main() {
  let total: i64 = 0;
  for (let round: usize = 0; round < 2000; round++) {
    const b = Buffer.alloc(1048576);
    b[round % 1048576] = 1;
    total += b[(round * 4099) % 1048576] as i64;
  }
  for (let round: usize = 0; round < 16; round++) {
    const b = Buffer.alloc(67108864);
    b[round * 65536] = 1;
    total += b[round * 65537] as i64 + b.length as i64;
  }
  console.log(total);
}
V
[ -f "$OUT/src/app10k/main.velt" ] || python3 "$ROOT/bench/compile/scale/app.py" 10000 "$OUT/src/app10k" >/dev/null
export VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off
instr() { # file with cachegrind's summary
  grep -E "I +refs" "$1" | awk '{gsub(",","",$NF); print $NF}'
}
compile() { # velt std runtime mode program tag
  local home="$OUT/home-$6"
  rm -rf "$home"
  mkdir -p "$home"
  local args=(check "$5")
  [ "$4" = debug ] && args=(build "$5" -o "$OUT/bin-$6")
  [ "$4" = release ] && args=(build --release "$5" -o "$OUT/bin-$6")
  VELT_HOME="$home" VELT_STD="$2" VELT_SUPPORT_LIB="$3" valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "$1" "${args[@]}" 2> "$OUT/cg-$6.txt" >/dev/null
  instr "$OUT/cg-$6.txt"
}
run() { # velt std runtime program tag: builds it (release), runs it under cachegrind
  local exe="$OUT/run-$5"
  VELT_STD="$2" VELT_SUPPORT_LIB="$3" "$1" build --release "$4" -o "$exe" > /dev/null 2>&1
  VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    "$exe" > "$OUT/out-$5.txt" 2> "$OUT/cg-$5.txt"
  instr "$OUT/cg-$5.txt"
}
row() { # name base head
  printf "%s\t%s\t%s\t%s\n" "$1" "$2" "$3" \
    "$(awk -v b="$2" -v h="$3" 'BEGIN{printf "%+.2f%%", (h-b)*100/b}')"
}
printf "row\tbase\thead\tdelta\n"
for p in "$ROOT/bench/stdport/bytes_alloc.velt" "$OUT/src/alloc_small.velt" "$OUT/src/alloc_large.velt"; do
  n=$(basename "$p" .velt)
  b=$(run "$BV" "$BS" "$BR" "$p" "b-$n")
  h=$(run "$HV" "$HS" "$HR" "$p" "h-$n")
  cmp -s "$OUT/out-b-$n.txt" "$OUT/out-h-$n.txt" || echo "$n: output differs" >&2
  row "run $n" "$b" "$h"
done
for n in hello app10k; do
  p="$OUT/src/$n.velt"
  [ "$n" = app10k ] && p="$OUT/src/app10k/main.velt"
  for m in check debug release; do
    b=$(compile "$BV" "$BS" "$BR" $m "$p" "b-$n-$m")
    h=$(compile "$HV" "$HS" "$HR" $m "$p" "h-$n-$m")
    row "$m $n" "$b" "$h"
    if [ "$m" != check ]; then
      row "size $m $n" "$(stat -c %s "$OUT/bin-b-$n-$m")" "$(stat -c %s "$OUT/bin-h-$n-$m")"
    fi
  done
done
