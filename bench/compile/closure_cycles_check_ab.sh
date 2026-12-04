#!/usr/bin/env bash
# Instructions of `velt check` at two toolchains for #3310 (the cycle lint reports closures that
# hold each other; a module constant read through a function a closure calls asks for its type):
# hello and bench/compile/scale/app.py's 10k-line application, plain and with `--perf` (the
# lints), one thread, a fresh VELT_HOME, the `velt` process only. Linux, cachegrind.
#
#   bench/compile/closure_cycles_check_ab.sh BASE_VELT BASE_STD HEAD_VELT HEAD_STD WORK
#
# Prints one line per row: name, base, head, change.
set -euo pipefail
BV=$1 BS=$2 HV=$3 HS=$4 OUT=$5
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$OUT/src"
printf 'function main() {\n  console.log("hello");\n}\n' > "$OUT/src/hello.velt"
[ -f "$OUT/src/app10k/main.velt" ] || python3 "$ROOT/bench/compile/scale/app.py" 10000 "$OUT/src/app10k" > /dev/null
export VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off
instr() { grep -E "I +refs" "$1" | awk '{gsub(",","",$NF); print $NF}'; }
check() { # velt std program tag [flag]
  local home="$OUT/home-$4"
  rm -rf "$home"; mkdir -p "$home"
  VELT_HOME="$home" VELT_STD="$2" valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "$1" check ${5:-} "$3" 2> "$OUT/cg-$4.txt" > /dev/null || true
  instr "$OUT/cg-$4.txt"
}
row() { printf "%s\t%s\t%s\t%s\n" "$1" "$2" "$3" "$(awk -v b="$2" -v h="$3" 'BEGIN{printf "%+.2f%%", (h-b)*100/b}')"; }
for n in hello app10k; do
  p="$OUT/src/$n.velt"; [ "$n" = app10k ] && p="$OUT/src/app10k/main.velt"
  row "check $n" "$(check "$BV" "$BS" "$p" "b-$n")" "$(check "$HV" "$HS" "$p" "h-$n")"
  row "check --perf $n" "$(check "$BV" "$BS" "$p" "b-$n-perf" --perf)" "$(check "$HV" "$HS" "$p" "h-$n-perf" --perf)"
done
