#!/usr/bin/env bash
# Instructions (cachegrind) of the programs `JSON.stringify(value, replacer)`'s walk runs in
# (bench/json/replacer.velt, replacer_any_hooked, replacer_any_plain, replacer_tree, and
# recursive.velt for the writer without a replacer), each built `--release` with one `velt`
# against the std of BASE_REF and against this tree's std, and the `velt` process of building
# hello and the 10k-line application with each std: for a change to std alone (#3943). Linux
# only (valgrind).
#
#   bench/json/replacer_tree_ab.sh VELT BASE_REF WORKDIR
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
VELT=$1
REF=$2
WORK=$3
mkdir -p "$WORK/base"
WORK=$(cd "$WORK" && pwd)
rm -rf "$WORK/base/std"
git -C "$ROOT" archive "$REF" std | tar -x -C "$WORK/base"
python3 "$ROOT/bench/compile/scale/app.py" 10000 "$WORK/app" > /dev/null
export VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off
refs() { sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,; }
row() {
  awk -v r="$1" -v b="$2" -v h="$3" 'BEGIN { printf "%-28s %14d %14d %+7.2f%%\n", r, b, h, (h - b) * 100 / b }'
}
for b in replacer replacer_any_hooked replacer_any_plain replacer_tree recursive; do
  for side in base head; do
    std=$ROOT/std
    [ "$side" = base ] && std=$WORK/base/std
    VELT_HOME=$WORK/home-$side VELT_STD=$std "$VELT" build --release "$ROOT/bench/json/$b.velt" \
      -o "$WORK/$b-$side" > /dev/null
    n=$(valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
      "$WORK/$b-$side" 2>&1 > /dev/null | refs)
    eval "${side}=$n"
  done
  cmp -s <("$WORK/$b-base") <("$WORK/$b-head") || echo "$b: the outputs differ" >&2
  row "run $b" "$base" "$head"
done
for p in hello app10k; do
  src=$ROOT/tests/golden/m1/hello.velt
  [ "$p" = app10k ] && src=$WORK/app/main.velt
  for side in base head; do
    std=$ROOT/std
    [ "$side" = base ] && std=$WORK/base/std
    home=$WORK/bhome-$side-$p
    rm -rf "$home"
    mkdir -p "$home"
    n=$(cd "$WORK" && VELT_HOME=$home VELT_STD=$std valgrind --tool=cachegrind --cache-sim=no \
      --cachegrind-out-file=/dev/null "$VELT" build "$src" -o "$WORK/$p-$side" 2>&1 > /dev/null | refs)
    eval "${side}=$n"
  done
  row "build $p (velt)" "$base" "$head"
done
