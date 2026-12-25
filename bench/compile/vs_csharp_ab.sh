#!/usr/bin/env bash
# Instructions of the bench/vs-csharp programs (cachegrind, the program only), two compiler
# trees side by side: each tree's own velt, std and release runtime library. The programs are
# built with `velt build --release --cpu x86-64-v2` and run as `<driver> all <n/scale> 1 0`; the
# outputs are compared with the `ns` timings removed.
#
#   bench/compile/vs_csharp_ab.sh <base tree> <head tree> <bench dir> <work dir> [scale] [names...]
#
# <bench dir> holds the structures' folders (bench/vs-csharp of #3996). A tree needs
# `target/debug/velt` (or `target/release/velt`) and `target/release/libvelt_support.a`. Prints
# `<name> base=<n> head=<n> change=<%> outputs equal|DIFFER` lines. Needs valgrind.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
base=$1 head=$2 bench=$3 work=$4
scale=${5:-20}
shift $(($# < 5 ? $# : 5))
names=("$@")
[ ${#names[@]} -eq 0 ] && names=(rbtree btree dlist unionfind radix heap rtree hashmap skiplist)
declare -A n=([btree]=4000000 [dlist]=3000000 [hashmap]=2000000 [heap]=2000000 [radix]=1500000
  [rbtree]=1500000 [rtree]=400000 [skiplist]=1000000 [unionfind]=4000000)
mkdir -p "$work"
velt_of() { [ -x "$1/target/release/velt" ] && echo "$1/target/release/velt" || echo "$1/target/debug/velt"; }
refs() { sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d , | tail -n 1; }
for key in "${names[@]}"; do
  entries=$(( ${n[$key]} / scale ))
  for side in base head; do
    tree=$base
    [ "$side" = head ] && tree=$head
    home=$(mktemp -d "$work/home.XXXXXX")
    VELT_STD=$tree/std VELT_HOME=$home VELT_BUILD_CACHE=off VELT_SUPPORT_LIB=$tree/target/release/libvelt_support.a \
      "$(velt_of "$tree")" build --release --cpu x86-64-v2 "$bench/$key/driver.velt" -o "$work/$key.$side" >/dev/null
    valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
      "$work/$key.$side" all "$entries" 1 0 >"$work/$key.$side.out" 2>"$work/$key.$side.cg"
  done
  same=DIFFER
  if diff -q <(sed 's/"ns":[0-9]*//g' "$work/$key.base.out") <(sed 's/"ns":[0-9]*//g' "$work/$key.head.out") >/dev/null; then
    same=equal
  fi
  awk -v k="$key" -v b="$(refs <"$work/$key.base.cg")" -v h="$(refs <"$work/$key.head.cg")" -v s="$same" \
    'BEGIN { printf "%-10s base=%d head=%d change=%+.2f%% outputs %s\n", k, b, h, (h - b) * 100 / b, s }'
done
