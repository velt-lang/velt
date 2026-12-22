#!/usr/bin/env bash
# Tuple views (#3055): instructions (cachegrind, VELT_THREADS=1) of the tuple rows in this folder,
# `--release` and debug, and of `velt build --release` of hello and the 10k-line app (velt only,
# fresh VELT_HOME, caches off), for one built tree:
#
#   bench/tuple_view/run.sh <label> <tree> <velt binary> [<out.tsv>]
#
# Prints `<label> <row> <mode> instr=<n>` per row (`instr=fail` when the program does not
# build: view_loop with a compiler without tuple views), and appends them to <out.tsv> if
# given. Run it for base and head on one machine and compare. The rows:
#   no_view     tuple reads, writes and destructuring with no tuple view type: as before;
#   view_types  the same loop where `[number, string]` is a view type but holds no view;
#   view_loop   reads and writes through a view and its original (head only).
# The VIR of programs without views: bench/vir_diff.sh <base velt> <head velt> (no_view must
# not differ; view_types and view_loop do).
set -eu
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
label=$1
tree=$(cd "$2" && pwd)
velt=$3
out=${4:-/dev/null}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export VELT_STD="$tree/std" VELT_THREADS=1
here=$(cd "$(dirname "$0")" && pwd)

instr() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,
}

for row in no_view view_types view_loop; do
  for mode in release debug; do
    flag=""
    [ "$mode" = release ] && flag="--release"
    if VELT_BUILD_CACHE=off "$velt" build $flag "$here/$row.velt" -o "$work/row" >/dev/null 2>&1; then
      n=$(instr "$work/row")
    else
      n=fail
    fi
    rm -f "$work/row"
    echo "$label $row $mode instr=$n" | tee -a "$out"
  done
done

python3 "$tree/bench/compile/scale/app.py" 10000 "$work/app10k" >/dev/null
for p in "$tree/tests/golden/m1/hello.velt" "$work/app10k/main.velt"; do
  home=$(mktemp -d)
  n=$(VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off VELT_HOME="$home" \
    instr "$velt" build --release "$p" -o "$work/b")
  rm -rf "$home"
  rm -f "$work/b"
  echo "$label build_$(basename "$(dirname "$p")")_$(basename "$p" .velt) release instr=$n" | tee -a "$out"
done
