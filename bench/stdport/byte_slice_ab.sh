#!/usr/bin/env bash
# Instructions (cachegrind) of what moving the cut of a byte range into std touches (#2196 track
# K S5b, std/lang/string/byte_slice.velt), with two trees' release velt and release runtime:
#
#   bench/stdport/byte_slice_ab.sh BASE_TREE BASE_TARGET HEAD_TREE HEAD_TARGET [WORK]
#
# Each target directory must hold `release/velt` and the release runtime (`cargo build --release
# -p veltc --bin velt` and `cargo build --release -p velt_support`). Build rows (the
# `velt` process only: the linker is not followed): hello and the 10k-line application of the
# build-speed yardstick (app.py). Run rows, built with `--release` from the head tree's copy of
# each program, whose outputs must agree: the string methods (stdport string_methods,
# string_methods_wide, string_methods_long, typical/strings), bench/strings_utf16/*, the regex
# rows (lines, literal, long, units) and the JSON rows (parse_value, navigate, parse_typed).
# Prints `row base head change`.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
BASE=${1:?base tree}
BASE_T=${2:?base target dir}
HEAD=${3:?head tree}
HEAD_T=${4:?head target dir}
W=${5:-${TMPDIR:-/tmp}/byte-slice-ab}
mkdir -p "$W/app" "$W/cg" "$W/tc-base" "$W/tc-head" "$W/src"
# Copies, so a build in either tree during the run doesn't change what is measured.
for side in base head; do
  t=$BASE_T
  [[ $side == head ]] && t=$HEAD_T
  cp "$t/release/velt" $(ls "$t"/release/libvelt_rt.a "$t"/release/libvelt_rt_shared.* "$t"/release/libvelt_support.a 2>/dev/null) "$W/tc-$side/"
done
python3 "$HEAD/bench/compile/scale/app.py" 10000 "$W/app" > /dev/null
RUNS=()
for f in stdport/string_methods stdport/string_methods_wide stdport/string_methods_long \
  typical/strings strings_utf16/append strings_utf16/char_code_at strings_utf16/csv \
  strings_utf16/for_of strings_utf16/json strings_utf16/slice strings_utf16/sort regex/lines \
  regex/literal regex/long regex/units json/parse_value json/navigate json/parse_typed; do
  name=$(echo "$f" | tr / _)
  cp "$HEAD/bench/$f.velt" "$W/src/$name.velt"
  RUNS+=("$name")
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
  awk -v r="$1" -v b="$2" -v h="$3" 'BEGIN { printf "%-34s %14d %14d %+7.2f%%\n", r, b, h, (h - b) * 100 / b }'
}
src_of() { # tree name
  case $2 in
    hello) echo "$1/tests/golden/m1/hello.velt" ;;
    app10k) echo "$W/app/main.velt" ;;
    *) echo "$W/src/$2.velt" ;;
  esac
}
for name in hello app10k; do
  for side in base head; do
    tree=$BASE
    [[ $side == head ]] && tree=$HEAD
    n=$(build $side "$tree" "$name" build "$(src_of "$tree" $name)" -o "$W/$name-$side")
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
