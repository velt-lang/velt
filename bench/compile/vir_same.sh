#!/usr/bin/env bash
# Is the VIR of each program the same with two compilers, each with its own tree (std and the
# program read from it)? For a change that must leave programs without a new construct as they
# were (#1593: programs without per-object key orders). The trees' paths, which VIR names in
# source locations, are written as `<tree>` before comparing.
#
#   bench/compile/vir_same.sh <base velt> <base tree> <head velt> <head tree> <work dir> <program>...
#
# A program is a path relative to the trees. Prints `same <program>` or `DIFF <program>` lines.
set -uo pipefail
base=$1 base_tree=$2 head=$3 head_tree=$4 work=$5
shift 5
mkdir -p "$work"
for p in "$@"; do
  n=$(echo "$p" | tr / _)
  VELT_STD=$base_tree/std VELT_BUILD_CACHE=off "$base" build --emit vir "$base_tree/$p" 2>&1 |
    sed "s#$base_tree#<tree>#g" > "$work/$n.base.vir"
  VELT_STD=$head_tree/std VELT_BUILD_CACHE=off "$head" build --emit vir "$head_tree/$p" 2>&1 |
    sed "s#$head_tree#<tree>#g" > "$work/$n.head.vir"
  if cmp -s "$work/$n.base.vir" "$work/$n.head.vir"; then echo "same $p"; else echo "DIFF $p"; fi
done
