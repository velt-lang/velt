#!/usr/bin/env bash
# Instructions (cachegrind) and sizes of what moving the case mapping of text that is not ASCII
# into std touches (#2196), with two trees' release velt and release runtime:
#
#   bench/compile/case_wide_ab.sh BASE_TREE BASE_TARGET HEAD_TREE HEAD_TARGET [WORK]
#
# Each target directory must hold `release/velt` and the release runtime (`cargo build --release
# -p veltc --bin velt` and `cargo build --release -p velt_support`). Build rows (the
# `velt` process only: the linker is not followed): hello, the 10k-line application of the
# build-speed yardstick (app.py) and bench/stdport/string_case_wide.velt. Size rows: the three
# built with `--release`. Run rows: the stdport string rows, bench/typical/strings.velt and
# bench/stdport/string_case_wide.velt (the head tree's copy for both sides), built with
# `--release`. Prints `row base head change`.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
BASE=${1:?base tree}
BASE_T=${2:?base target dir}
HEAD=${3:?head tree}
HEAD_T=${4:?head target dir}
W=${5:-${TMPDIR:-/tmp}/case-wide-ab}
mkdir -p "$W/app" "$W/cg" "$W/tc-base" "$W/tc-head" "$W/src"
# Copies, so a build in either tree during the run doesn't change what is measured.
for side in base head; do
  t=$BASE_T
  [[ $side == head ]] && t=$HEAD_T
  cp "$t/release/velt" $(ls "$t"/release/libvelt_rt.a "$t"/release/libvelt_rt_shared.* "$t"/release/libvelt_support.a 2>/dev/null) "$W/tc-$side/"
done
python3 "$HEAD/bench/compile/scale/app.py" 10000 "$W/app" > /dev/null
for f in stdport/string_methods stdport/string_methods_wide stdport/string_methods_long \
  stdport/string_case_wide typical/strings; do
  cp "$HEAD/bench/$f.velt" "$W/src/$(basename "$f").velt"
done
export VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off
build() { # side tree row args...
  local side=$1 tree=$2 row=$3
  shift 3
  local home="$W/home-$side-$row"
  rm -rf "$home"
  mkdir -p "$home"
  (cd "$W" && VELT_HOME=$home VELT_STD=$tree/std valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file="$W/cg/$side-$row.out" "$W/tc-$side/velt" "$@" > "$W/$side-$row.log" 2>&1) ||
    echo "$side $row: velt failed" >&2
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
src_of() { # tree name
  case $2 in
    hello) echo "$1/tests/golden/m1/hello.velt" ;;
    app10k) echo "$W/app/main.velt" ;;
    *) echo "$W/src/$2.velt" ;;
  esac
}
for name in hello app10k string_case_wide; do
  for side in base head; do
    tree=$BASE
    [[ $side == head ]] && tree=$HEAD
    n=$(build $side "$tree" "$name" build "$(src_of "$tree" $name)" -o "$W/$name-$side")
    eval "${side}_b=$n"
  done
  row "$name build" "$base_b" "$head_b"
done
for name in hello app10k string_case_wide string_methods string_methods_wide string_methods_long strings; do
  for side in base head; do
    tree=$BASE
    [[ $side == head ]] && tree=$HEAD
    build $side "$tree" "$name-rel" build --release "$(src_of "$tree" $name)" -o "$W/$name-rel-$side" > /dev/null
    eval "${side}_s=$(stat -c %s "$W/$name-rel-$side")"
  done
  row "$name size" "$base_s" "$head_s"
done
for name in string_case_wide string_methods string_methods_wide string_methods_long strings; do
  for side in base head; do
    n=$(run $side "$name" "$W/$name-rel-$side")
    eval "${side}_r=$n"
  done
  cmp -s "$W/run-base-$name.txt" "$W/run-head-$name.txt" || echo "$name: the outputs differ" >&2
  row "$name run" "$base_r" "$head_r"
done
