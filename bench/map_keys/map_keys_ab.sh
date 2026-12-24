#!/usr/bin/env bash
# Map key shapes (bench/map_keys/map_keys.velt) for two compilers with one std and runtime
# library: each row built `--release` by both, run interleaved, the least of 3. On macOS cycles and
# instructions retired (`/usr/bin/time -l`); elsewhere instructions (cachegrind).
#
#   bench/map_keys/map_keys_ab.sh <base velt> <head velt> [<rows>]
#
# <rows>: space-separated `mode:n` (default: every mode at 256, 1000, 30000, 262144, 1000000 keys,
# k-mers at k = 1, 4, 9, 12). VELT_STD and VELT_SUPPORT_LIB are passed through; BASE_STD and
# HEAD_STD give each compiler a std of its own.
set -eu
base=$1
head=$2
here=$(cd "$(dirname "$0")" && pwd)
rows=${3:-}
if [ -z "$rows" ]; then
  for m in 1 2 3 4 6 7 8 9; do
    for n in 256 1000 30000 262144 1000000; do rows="$rows $m:$n"; done
  done
  rows="$rows 5:1 5:4 5:9 5:12"
fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
env ${BASE_STD:+"VELT_STD=$BASE_STD"} "$base" build --release "$here/map_keys.velt" -o "$work/base" > /dev/null
env ${HEAD_STD:+"VELT_STD=$HEAD_STD"} "$head" build --release "$here/map_keys.velt" -o "$work/head" > /dev/null

measure() {
  if [ "$(uname)" = Darwin ]; then
    /usr/bin/time -l "$@" 2>&1 >/dev/null |
      awk '/instructions retired/{a=$1}/cycles elapsed/{b=$1}END{printf "%.3fG cycles %.3fG instr\n", b/1e9, a/1e9}'
  else
    valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
      sed -n 's/.*I *refs: *//p' | tr -d , | awk '{printf "%.3fG instr\n", $1/1e9}'
  fi
}

for r in $rows; do
  mode=${r%%:*}
  n=${r#*:}
  for v in base head; do
    best=$(for i in 1 2 3; do measure "$work/$v" "$mode" "$n"; done | sort -n | head -1)
    echo "mode=$mode n=$n $v $best size=$("$work/$v" "$mode" "$n")"
  done
done
