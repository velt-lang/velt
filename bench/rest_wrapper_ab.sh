#!/bin/bash
# What rest wrappers (#4412) cost: per program, the instructions (cachegrind, one thread) of
# `velt check`, of `velt build --release` (velt itself: clang and the linker are not followed),
# and of running the built program, for two velt builds,
# each with its own standard library and release runtime.
#
# usage: BASE=<base checkout> HEAD=<head checkout> BASE_T=<base target dir> HEAD_T=<head target dir> \
#   WORK=<dir> bench/rest_wrapper_ab.sh <program.velt>...
# Each target dir holds `release/velt` and the release runtime (`cargo build --release -p veltc
# --bin velt -p velt_rt -p velt_rt_shared`). Prints `<program> <step> base=<n> head=<n> change=<%>`
# rows; a step either side fails is shown as `failed`.
set -u
: "${BASE:?}" "${HEAD:?}" "${BASE_T:?}" "${HEAD_T:?}" "${WORK:?}"
mkdir -p "$WORK"
export VELT_BUILD_CACHE=off VELT_THREADS=1 VELT_PREBUILT_HOOKS=0

# instr <out file> <cmd...>: the instructions of one run (a `velt check` that reports errors
# counts too: sigx's files have some on both sides), or "failed" when it didn't finish.
instr() {
  local out=$1 n
  shift
  valgrind --tool=cachegrind --cache-sim=no --trace-children=no \
    --cachegrind-out-file=/dev/null "$@" >"$out" 2>"$out.err"
  n=$(sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' "$out.err" | tr -d ,)
  echo "${n:-failed}"
}

# side <checkout> <target> <program> <tag>: check, build and run instructions.
side() {
  local src=$1 t=$2 p=$3 tag=$4
  local exe=$WORK/$(basename "$p" .velt)-$tag
  export VELT_STD=$src/std VELT_RT_LIB=$t/release/libvelt_rt.a
  local c b r
  c=$(instr "$WORK/check-$tag.out" "$t/release/velt" check "$p")
  b=$(instr "$WORK/build-$tag.out" "$t/release/velt" build --release "$p" -o "$exe")
  if [ -x "$exe" ]; then
    r=$(instr "$WORK/run-$tag.out" "$exe")
  else
    r=failed
  fi
  echo "$c $b $r"
}

change() {
  if [[ $1 == failed || $2 == failed ]]; then
    echo n/a
  else
    awk -v a="$1" -v b="$2" 'BEGIN { printf "%+.2f%%", (b - a) * 100 / a }'
  fi
}

for p in "$@"; do
  read -r cb bb rb <<<"$(side "$BASE" "$BASE_T" "$p" base)"
  read -r ch bh rh <<<"$(side "$HEAD" "$HEAD_T" "$p" head)"
  if [[ $rb != failed && $rh != failed ]] && ! cmp -s "$WORK/run-base.out" "$WORK/run-head.out"; then
    echo "$p: base and head print different output"
  fi
  echo "$p check base=$cb head=$ch change=$(change "$cb" "$ch")"
  echo "$p build(velt only) base=$bb head=$bh change=$(change "$bb" "$bh")"
  echo "$p run base=$rb head=$rh change=$(change "$rb" "$rh")"
done
