#!/usr/bin/env bash
# Instructions (cachegrind) of two `velt`s: `velt check`, `velt build` and `velt build --release`
# of each program (velt only: cachegrind does not follow the linker), then the programs each side
# builds, debug and release: instructions of a run and size.
#
#   bench/build/instr_rows.sh <base velt> <head velt> <work dir> <program.velt>...
#
# Linux, needs valgrind. Set VELT_STD to the std both read (or leave each side to find its own).
# The `velt` rows run without the build cache and the prebuilt hook objects, on one thread.
# M5 step 2 of #2196 (debug programs link velt_support's archive, not the shared runtime) used it.
set -euo pipefail
[ $# -ge 4 ] || { sed -n '2,10p' "$0"; exit 2; }
BASE=$1 HEAD=$2 WORK=$3; shift 3
mkdir -p "$WORK"
ir() { # <log> <command...>: instructions retired
  local log=$1; shift
  timeout 1800 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" \
    > "$log.out" 2> "$log" || { echo "failed: $* (see $log)" >&2; exit 1; }
  grep -oP 'I\s+refs:\s+\K[\d,]+' "$log" | tr -d ,
}
row() { awk -v n="$1" -v b="$2" -v h="$3" 'BEGIN { printf "| %s | %d | %d | %+.2f%% |\n", n, b, h, (h - b) * 100 / b }'; }
echo "| row | base | head | change |"
echo "|---|---:|---:|---:|"
for src in "$@"; do
  p=$(basename "$src" .velt)
  for k in check build "build --release"; do
    declare -A n=()
    for side in base head; do
      velt=$BASE; [ $side = head ] && velt=$HEAD
      out=(); [ "$k" = check ] || out=(-o "$WORK/$p.v.$side")
      # shellcheck disable=SC2086
      n[$side]=$(VELT_BUILD_CACHE=off VELT_PREBUILT_HOOKS=0 VELT_THREADS=1 \
        ir "$WORK/v.$side" "$velt" $k "$src" "${out[@]}")
    done
    row "velt $k $p (velt only)" "${n[base]}" "${n[head]}"
  done
  for k in "" --release; do
    declare -A n=() z=()
    for side in base head; do
      velt=$BASE; [ $side = head ] && velt=$HEAD
      exe=$WORK/$p.r.$side
      # shellcheck disable=SC2086
      "$velt" build $k "$src" -o "$exe" > "$WORK/b.$side" 2>&1 ||
        { echo "$side: velt build $k $src failed (see $WORK/b.$side)" >&2; exit 1; }
      n[$side]=$(ir "$WORK/r.$side" "$exe")
      z[$side]=$(stat -c %s "$exe")
    done
    row "run $p ${k:-debug}" "${n[base]}" "${n[head]}"
    row "size $p ${k:-debug} (bytes)" "${z[base]}" "${z[head]}"
  done
done
