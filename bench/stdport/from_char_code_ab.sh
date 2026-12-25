#!/usr/bin/env bash
# Instructions (cachegrind) of what moving `String.fromCharCode` into std touches (#2196 track K
# S5a), with one release toolchain and two trees' std (the change is std code; the runtime keeps
# the deleted extern on the base side):
#
#   bench/stdport/from_char_code_ab.sh BASE_TREE HEAD_TREE TARGET [WORK]
#
# TARGET must hold `release/velt` and the release runtime of the BASE tree (`cargo build
# --release -p veltc --bin velt` and `cargo build --release -p velt_support`).
# Build rows (the `velt` process only: the linker is not followed): hello and
# bench/stdport/from_char_code.velt. Run rows, built with `--release` from the head tree's copy of
# each program: bench/strings_utf16/*.velt, bench/stdport/string_methods_wide.velt and
# bench/stdport/from_char_code.velt; their outputs must agree. Prints `row base head change`.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
BASE=${1:?base tree}
HEAD=${2:?head tree}
T=${3:?target dir}
W=${4:-${TMPDIR:-/tmp}/from-char-code-ab}
mkdir -p "$W/cg" "$W/tc" "$W/src"
# A copy, so a build in the target directory during the run doesn't change what is measured.
cp "$T/release/velt" $(ls "$T"/release/libvelt_rt.a "$T"/release/libvelt_rt_shared.* "$T"/release/libvelt_support.a 2>/dev/null) "$W/tc/"
RUNS=()
for f in "$HEAD"/bench/strings_utf16/*.velt "$HEAD/bench/stdport/string_methods_wide.velt" \
  "$HEAD/bench/stdport/from_char_code.velt"; do
  name=$(basename "$f" .velt)
  cp "$f" "$W/src/$name.velt"
  RUNS+=("$name")
done
cp "$HEAD/tests/golden/m1/hello.velt" "$W/src/hello.velt"
export VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off
build() { # side tree row args...
  local side=$1 tree=$2 row=$3
  shift 3
  local home="$W/home-$side-$row"
  rm -rf "$home"
  mkdir -p "$home"
  (cd "$W" && VELT_HOME=$home VELT_STD=$tree/std valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file="$W/cg/$side-$row.out" "$W/tc/velt" "$@" > "$W/$side-$row.log" 2>&1) ||
    { echo "$side $row: velt failed" >&2; cat "$W/$side-$row.log" >&2; exit 1; }
  if grep -q "debug build of the runtime\|is a debug build" "$W/$side-$row.log"; then
    echo "$side $row: linked a debug runtime" >&2
    exit 1
  fi
  awk '/^summary:/ { print $2 }' "$W/cg/$side-$row.out"
}
run() { # side row exe
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file="$W/cg/run-$1-$2.out" "$3" > "$W/run-$1-$2.txt" 2> /dev/null
  awk '/^summary:/ { print $2 }' "$W/cg/run-$1-$2.out"
}
row() {
  awk -v r="$1" -v b="$2" -v h="$3" 'BEGIN { printf "%-26s %14d %14d %+7.2f%%\n", r, b, h, (h - b) * 100 / b }'
}
for name in hello from_char_code; do
  for side in base head; do
    tree=$BASE
    [[ $side == head ]] && tree=$HEAD
    n=$(build $side "$tree" "$name" build "$W/src/$name.velt" -o "$W/$name-dbg-$side")
    eval "${side}_b=$n"
  done
  row "$name build" "$base_b" "$head_b"
done
for name in "${RUNS[@]}"; do
  for side in base head; do
    tree=$BASE
    [[ $side == head ]] && tree=$HEAD
    build $side "$tree" "$name-rel" build --release "$W/src/$name.velt" -o "$W/$name-rel-$side" > /dev/null
    n=$(run $side "$name" "$W/$name-rel-$side")
    eval "${side}_r=$n"
  done
  if ! cmp -s "$W/run-base-$name.txt" "$W/run-head-$name.txt"; then
    echo "$name: outputs differ" >&2
    exit 1
  fi
  row "$name run" "$base_r" "$head_r"
done
