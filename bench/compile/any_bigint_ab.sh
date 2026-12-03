#!/usr/bin/env bash
# Instructions (cachegrind) and sizes of what the bigint operators of `any` cost a program (#4233):
# two trees' velt, each with its own std and runtime:
#
#   bench/compile/any_bigint_ab.sh BASE_TREE BASE_TARGET HEAD_TREE HEAD_TARGET [WORK]
#
# Each target directory must hold `debug/velt`, and the debug and the release runtime (`cargo build
# -p veltc --bin velt`, `cargo build [--release] -p velt_rt -p velt_rt_shared`). Programs: hello,
# tests/golden/std/array_flat_map_reduce (adds and compares `any`s, makes no bigint) and the
# 10k-line application (scale/app.py), each built debug and `--release` (the `velt` process only),
# with the executable's size and the instructions of one run; and one run of
# bench/any_ops/bigint_text.velt (the head tree's for both sides). Prints `row base head change`.
set -euo pipefail
BASE=${1:?base tree}
BASE_T=${2:?base target dir}
HEAD=${3:?head tree}
HEAD_T=${4:?head target dir}
W=${5:-${TMPDIR:-/tmp}/any-bigint-ab}
mkdir -p "$W/app"
python3 "$HEAD/bench/compile/scale/app.py" 10000 "$W/app" > /dev/null
export VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off VELT_THREADS=1
cg() { # out-file command...
  local out=$1
  shift
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file="$out" "$@" > "$out.log" 2>&1 < /dev/null ||
    { echo "failed: $*" >&2; exit 1; }
}
refs() { awk '/^summary:/ { print $2 }' "$1"; }
build() { # side mode source exe
  local tree=$BASE t=$BASE_T flag=() rt=debug
  [[ $1 == head ]] && tree=$HEAD t=$HEAD_T
  [[ $2 == release ]] && flag=(--release) rt=release
  VELT_STD=$tree/std VELT_RT_LIB=$t/$rt/libvelt_rt.a cg "$4.build" "$t/debug/velt" build "${flag[@]}" "$3" -o "$4"
}
row() {
  awk -v r="$1" -v b="$2" -v h="$3" 'BEGIN { printf "%-26s %14d %14d %+7.2f%%\n", r, b, h, (h - b) * 100 / b }'
}
for name in hello any app10k; do
  for mode in debug release; do
    for side in base head; do
      tree=$BASE
      [[ $side == head ]] && tree=$HEAD
      case $name in
        hello) src=$tree/tests/golden/m1/hello.velt ;;
        any) src=$tree/tests/golden/std/array_flat_map_reduce.velt ;;
        app10k) src=$W/app/main.velt ;;
      esac
      build $side $mode "$src" "$W/$name-$mode-$side"
      cg "$W/$name-$mode-$side.run" "$W/$name-$mode-$side"
    done
    b=$W/$name-$mode-base
    h=$W/$name-$mode-head
    row "$name $mode build" "$(refs "$b.build")" "$(refs "$h.build")"
    row "$name $mode size" "$(stat -c %s "$b")" "$(stat -c %s "$h")"
    row "$name $mode run" "$(refs "$b.run")" "$(refs "$h.run")"
  done
done
for side in base head; do
  build $side release "$HEAD/bench/any_ops/bigint_text.velt" "$W/bigint_text-$side"
  cg "$W/bigint_text-$side.run" "$W/bigint_text-$side"
done
row "bigint_text run" "$(refs "$W/bigint_text-base.run")" "$(refs "$W/bigint_text-head.run")"
