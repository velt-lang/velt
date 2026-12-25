#!/usr/bin/env bash
# What structs cost with each backend (#6182): the particle steps and the tuples here, and vecmath
# and particles of the folder above, each with a `struct` and with a variable per number, and
# ../ab/calls.velt (calls that are never inlined). For each the instructions executed in a debug
# build (Cranelift), a release build with Cranelift and one with LLVM.
#
#   bench/structs/backends/run.sh --velt PATH [--out DIR] [name...]
#
# Checks that the struct and the flat version print the same, then prints a Markdown table
# (cachegrind, VELT_THREADS=1; millions). TIMES=1 adds the best of 7 runs, with the process's start:
# a load that waits for the stores before it costs time, not instructions.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
VELT=
OUT=
names=()
while [ $# -gt 0 ]; do
  case "$1" in
    --velt) VELT=$2; shift 2 ;;
    --out) OUT=$2; shift 2 ;;
    -*) echo "usage: bench/structs/backends/run.sh --velt PATH [--out DIR] [name...]" >&2; exit 2 ;;
    *) names+=("$1"); shift ;;
  esac
done
[ -n "$VELT" ] || { echo "run.sh: --velt PATH is missing" >&2; exit 2; }
OUT=${OUT:-${CARGO_TARGET_DIR:-$HERE/../../../target}/bench-structs-backends}
mkdir -p "$OUT"
[ ${#names[@]} -gt 0 ] || names=(step step_number tuple vecmath particles)

count() {
  VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$1" \
    2>&1 >/dev/null | awk '/I *refs:/ { gsub(",", "", $NF); printf "%.1f", $NF / 1e6 }'
}
best() {
  for _ in 1 2 3 4 5 6 7; do
    local from=${EPOCHREALTIME/./}
    "$1" >/dev/null
    echo $((${EPOCHREALTIME/./} - from))
  done | sort -n | awk 'NR == 1 { printf " (%.1f ms)", $1 / 1000 }'
}

echo "| program | debug | release, Cranelift | release, LLVM |"
echo "|---|---:|---:|---:|"
row() {
  local name=$1 src=$2 line="| $1 |" mode exe
  for mode in debug cranelift llvm; do
    exe="$OUT/$name-$mode"
    case $mode in
      debug) "$VELT" build "$src" -o "$exe" >&2 ;;
      *) "$VELT" build --release --backend "$mode" "$src" -o "$exe" >&2 ;;
    esac
    "$exe" >"$exe.txt"
    line="$line $(count "$exe")"
    [ -z "${TIMES:-}" ] || line="$line$(best "$exe")"
    line="$line |"
  done
  echo "$line"
}
for name in "${names[@]}"; do
  dir=$HERE
  [ -f "$dir/${name}_flat.velt" ] || dir=$HERE/..
  row "${name}_flat" "$dir/${name}_flat.velt"
  row "${name}_struct" "$dir/${name}_struct.velt"
  for mode in debug cranelift llvm; do
    if ! cmp -s "$OUT/${name}_flat-$mode.txt" "$OUT/${name}_struct-$mode.txt"; then
      echo "$name: the struct version prints something else ($mode)" >&2
      exit 1
    fi
  done
done
row calls "$HERE/../ab/calls.velt"
