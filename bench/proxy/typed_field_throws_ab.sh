#!/usr/bin/env bash
# Instructions (cachegrind) for #4396 (a typed proxy's field read throws what its traps throw),
# for one built tree: the proxy rows (typed_field_throws, proxy_signal, proxy_get, and #5424's
# record_throws) built and run `--release`, plus `velt check`, `velt build --release` and the built program's run of hello and
# the 10k-line app (velt only, fresh VELT_HOME, one thread, caches off).
#
#   bench/proxy/typed_field_throws_ab.sh <label> <tree> <velt binary> [<out.tsv>]
#
# Prints `<label> <row> <mode> instr=<n>` per row, and appends them to <out.tsv> if given. Run it
# for base and head on one machine, each with its release compiler and release runtime, and compare.
set -eu
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
label=$1
tree=$(cd "$2" && pwd)
velt=$3
out=${4:-/dev/null}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export VELT_STD="$tree/std" VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off

instr() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,
}

row() {
  echo "$label $1 instr=$2" | tee -a "$out"
}

for p in bench/proxy/typed_field_throws.velt bench/proxy/proxy_signal.velt bench/proxy/proxy_get.ts; do
  name=$(basename "$p")
  name=${name%.*}
  "$velt" build --release "$tree/$p" -o "$work/$name" >/dev/null 2>&1
  row "${name}_run" "$(instr "$work/$name")"
done

"$velt" build --release "$tree/bench/proxy/record_throws.velt" -o "$work/record_throws" >/dev/null 2>&1
for op in plain plainw proxy proxyw; do
  row "record_throws_$op" "$(instr "$work/record_throws" "$op")"
done

python3 "$tree/bench/compile/scale/app.py" 10000 "$work/app10k" >/dev/null
for p in "$tree/tests/golden/m1/hello.velt" "$work/app10k/main.velt"; do
  name=$(basename "$(dirname "$p")")_$(basename "$p" .velt)
  home=$(mktemp -d)
  row "check_$name" "$(VELT_HOME="$home" instr "$velt" check "$p")"
  row "build_$name" "$(VELT_HOME="$home" instr "$velt" build --release "$p" -o "$work/b_$name")"
  rm -rf "$home"
  row "run_$name" "$(instr "$work/b_$name")"
done
