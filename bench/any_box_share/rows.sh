#!/bin/bash
# Rows of a change to the boxes of `any` values: cachegrind instructions of release programs that copy,
# compare and call through `any`, built by a base and a head `velt` with the same std, one thread,
# prebuilt hooks off, a fresh VELT_HOME per build. Prints `<name> <base|head> build=<code> exit=<code>
# instr=<n>`, and `<name> OUTPUT-DIFFERS` when the two programs print different things.
#
# usage: bench/any_box_share/rows.sh <base velt dir> <head velt dir> <std dir> <work dir>
#   each velt dir holds a release `velt` and its release runtime (libvelt_support.a)
# Run from the repository root. Compile rows: bench/sigx_precompile/compile_rows.sh.
set -u
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
B=$1; H=$2; STD=$3; W=$4
mkdir -p "$W"
export VELT_STD=$STD VELT_PREBUILT_HOOKS=0 VELT_BUILD_STAMP=off VELT_THREADS=1
P="bench/any_calls/call_loop.velt bench/any_calls/any_sort.velt bench/any_calls/sort_named.velt
bench/any_subclass_calls.velt bench/closures.velt bench/closures_held.velt bench/closures_nested_callback.velt
bench/closures_borrowed.velt bench/counted_field_any.velt bench/any_ops/literal_flat.velt
bench/any_ops/literal_walk.velt bench/any_ops/fn_props.velt bench/any_ops/eq.ts bench/any_ops/hot.ts
bench/any_ops/cast_member.ts bench/any_text/mixed.ts bench/any_text/objects.ts"
for p in $P; do
  n=$(echo "${p#bench/}" | tr '/' '_'); n=${n%.*}
  for side in base head; do
    if [ $side = base ]; then V=$B; else V=$H; fi
    VELT_HOME=$W/home-$n-$side timeout 1800 "$V/velt" build --release "$p" -o "$W/$n-$side" > "$W/$n-$side.build.txt" 2>&1
    bx=$?
    grep -qi "debug build of the runtime" "$W/$n-$side.build.txt" && echo "$n $side DEBUG-RUNTIME"
    (cd "$W" && setsid timeout 1800 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
      "./$n-$side" > "$W/$n-$side.run.txt" 2>&1 < /dev/null)
    ex=$?
    echo "$n $side build=$bx exit=$ex instr=$(grep -E 'I *refs' "$W/$n-$side.run.txt" | tr -d ',' | sed 's/.*refs: *//')"
  done
  cmp -s <(grep -v '^==' "$W/$n-base.run.txt") <(grep -v '^==' "$W/$n-head.run.txt") || echo "$n OUTPUT-DIFFERS"
done
