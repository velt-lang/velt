#!/usr/bin/env bash
# Explicit dispose calls (bench/dispose_call/dispose_call.velt) for two compilers with one std and
# runtime library: each row built `--release` by both, run interleaved, the least of 3. On macOS
# cycles and instructions retired (`/usr/bin/time -l`); elsewhere instructions (cachegrind).
#
#   bench/dispose_call/dispose_call_ab.sh <base velt> <head velt> [<rows>]
#
# <rows>: space-separated `mode:n` (default: modes 1, 2 and 3 at 1000000 iterations). VELT_STD and
# VELT_SUPPORT_LIB are passed through.
set -eu
base=$1
head=$2
here=$(cd "$(dirname "$0")" && pwd)
rows=${3:-1:1000000 2:1000000 3:1000000}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
"$base" build --release "$here/dispose_call.velt" -o "$work/base" > /dev/null
"$head" build --release "$here/dispose_call.velt" -o "$work/head" > /dev/null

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
    echo "mode=$mode n=$n $v $best sum=$("$work/$v" "$mode" "$n")"
  done
done
