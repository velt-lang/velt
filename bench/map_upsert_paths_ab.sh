#!/usr/bin/env bash
# The hit and insert paths of `Map.upsert` (bench/map_upsert_paths.velt, #4337), its counting loop
# inlined into `main` (modes 1, 2) or out of line (3, 4), for several
# compilers: each built `--release`, every mode run. On Linux, instructions
# (cachegrind) in total and in the functions that run the counting loop (`velt_main` and
# `frequencies`, whichever holds it after inlining); on macOS, instructions retired.
#
#   bench/map_upsert_paths_ab.sh <name>=<velt>[:<std dir>] ... [-- <n>]
#
# A std dir (a tree's `std/`) builds that compiler's row with it, so a std-only change is a row
# of its own (`grow=/path/velt:/tree/std`). n: upserts per mode (default 10000000).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
specs=()
n=10000000
while [ $# -gt 0 ]; do
  if [ "$1" = -- ]; then
    n=$2
    break
  fi
  specs+=("$1")
  shift
done
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

for s in "${specs[@]}"; do
  name=${s%%=*}
  rest=${s#*=}
  velt=${rest%%:*}
  std=""
  [ "$rest" != "$velt" ] && std=${rest#*:}
  if [ -n "$std" ]; then
    VELT_STD=$std "$velt" build --release "$here/map_upsert_paths.velt" -o "$work/$name" > /dev/null
  else
    "$velt" build --release "$here/map_upsert_paths.velt" -o "$work/$name" > /dev/null
  fi
done

# macOS: instructions retired, the least of 3 runs.
retired() {
  for i in 1 2 3; do
    /usr/bin/time -l "$@" 2>&1 >/dev/null | awk '/instructions retired/{print $1}'
  done | sort -n | head -1 | awk '{printf "%.1fM instructions retired\n", $1 / 1e6}'
}

for mode in 1 2 3 4; do
  for s in "${specs[@]}"; do
    name=${s%%=*}
    echo "== mode=$mode n=$n $name: $("$work/$name" "$mode" "$n")"
    if [ "$(uname)" = Darwin ]; then
      retired "$work/$name" "$mode" "$n"
    else
      # Cachegrind counts the same every run: one run, its total and the functions with the
      # most instructions (the counting loop is in `frequencies` or, inlined, `velt_main`).
      out="$work/cg.$name.$mode"
      valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file="$out" \
        "$work/$name" "$mode" "$n" > /dev/null 2>&1
      cg_annotate "$out" | sed -n '/file:function/,/^$/p' | head -10
    fi
  done
done
