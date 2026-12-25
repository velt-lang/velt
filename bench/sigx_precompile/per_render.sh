#!/bin/bash
# Instructions per render of sigx's SSR scenarios, rendered from `jsx()` calls (`build.ts`) and from JSX
# (`build-jsx.tsx`, signalxjs/core#763), which the SSR precompile compiles into templates when sigx exports
# `jsxTemplate` and the rest (signalxjs/core#764; docs/internals/contracts/jsx.md "SSR precompile of an
# automatic runtime").
#
# usage: bench/sigx_precompile/per_render.sh <velt dir> <std dir> <kit> <out dir>
#   <velt dir>  a release `velt` with its release runtime (libvelt_support.a) beside it
#   <kit>       a sigx checkout with package.velt (this directory's) at its root, main2.ts at
#               experiments/velt-real/main2.ts and Node's HTML of each scenario at experiments/velt/out/node/
# Builds main2 once (`--release`), then cachegrinds 1 and 2 renders of {large-table-1k, deep-tree} x
# {calls, jsx}: one steady render is (2 renders - 1 render). Each HTML is compared with Node's.
# Prints `<scenario> <mode> renders=<n> <instructions> same-as-node|DIFF-FROM-NODE exit=<code>`.
set -u
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
V=$1; STD=$2; K=$3; R=$4
mkdir -p "$R/out"
cd "$K" || exit 1
t0=$(date +%s)
VELT_STD=$STD VELT_HOME=$R/home timeout 9000 "$V/velt" build experiments/velt-real/main2.ts --release -o "$R/main2" > "$R/build.txt" 2>&1
echo "build exit=$? secs=$(($(date +%s) - t0))"
grep -i "debug build of the runtime" "$R/build.txt"
for sc in large-table-1k deep-tree; do
  for mode in calls jsx; do
    for n in 1 2; do
      setsid timeout 7000 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file="$R/cg-$mode-$sc-$n.out" \
        "$R/main2" "$R/out" "$mode" "$sc" "$n" > "$R/cg-$mode-$sc-$n.txt" 2>&1 < /dev/null
      ex=$?
      same=$(cmp -s "experiments/velt/out/node/$sc.html" "$R/out/$mode-$sc.html" && echo same-as-node || echo DIFF-FROM-NODE)
      echo "$sc $mode renders=$n $(grep -E 'I *refs' "$R/cg-$mode-$sc-$n.txt" | tr -d ',' | sed 's/.*refs: *//') $same exit=$ex"
    done
  done
done
