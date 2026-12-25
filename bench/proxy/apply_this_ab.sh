#!/usr/bin/env bash
# Instructions (cachegrind) for #3999 (a proxy called as `o[k](x)` gets `o` as `thisArg`, and a
# conditional with one `any` branch is an `any`), for two built trees: rows that call dynamic
# values or proxies, and use `ThisFn` (closures_this), each built `--release` by that tree's
# compiler with its own std, plus `velt build --release` of hello and the 10k-line app (velt
# only, fresh VELT_HOME, one thread, caches off).
#
#   bench/proxy/apply_this_ab.sh <label> <tree> <velt binary> [<out.tsv>]
#
# Prints `<label> <row> <mode> instr=<n>` per row, and appends them to <out.tsv> if given. Run it
# for base and head on one machine and compare.
set -eu
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
label=$1
tree=$(cd "$2" && pwd)
velt=$3
out=${4:-/dev/null}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export VELT_STD="$tree/std"

instr() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,
}

for row in bench/any_ops/apply/this.velt bench/any_ops/apply/expr.velt bench/any_ops/apply/fn.velt \
  bench/any_ops/apply/args.velt bench/any_ops/fn_props.velt bench/closures_this.velt \
  bench/proxy/proxy_signal.velt bench/proxy/proxy_forward_receiver.velt \
  bench/proxy/proxy_array_methods.velt bench/proxy/proxy_get.ts \
  bench/proxy/member_call_route.velt \
  tests/golden/lang/proxy_callable_arrows.velt tests/golden/lang/any_fn_members_proxy.velt; do
  name=$(basename "$row")
  name=${name%.*}
  "$velt" build --release "$tree/$row" -o "$work/row" >/dev/null 2>&1
  echo "$label $name release instr=$(instr "$work/row")" | tee -a "$out"
done

python3 "$tree/bench/compile/scale/app.py" 10000 "$work/app10k" >/dev/null
for p in "$tree/tests/golden/m1/hello.velt" "$work/app10k/main.velt"; do
  home=$(mktemp -d)
  n=$(VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off VELT_HOME="$home" \
    instr "$velt" build --release "$p" -o "$work/b")
  rm -rf "$home"
  echo "$label build_$(basename "$(dirname "$p")")_$(basename "$p" .velt) release instr=$n" | tee -a "$out"
done
