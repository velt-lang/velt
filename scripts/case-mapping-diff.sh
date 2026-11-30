#!/usr/bin/env bash
# Compares the case mapping of every code point, and its part in the final sigma, with Node's:
# runs scripts/case-mapping-diff.velt built with `velt` (debug and --release) and in Node, and
# prints the differences. The tables are Unicode 17.0's, so Node must be 22.23 or newer.
#
#   scripts/case-mapping-diff.sh <velt> <node> <work dir>
set -euo pipefail
velt=$1 node=$2 work=$3
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$work"
"$node" -p '`${process.version}, Unicode ${process.versions.unicode}`'
cp "$here/case-mapping-diff.velt" "$work/case.ts"
"$node" --experimental-strip-types --no-warnings "$work/case.ts" > "$work/node.txt"
for mode in debug release; do
  flag=()
  [ $mode = debug ] || flag=(--release)
  "$velt" build ${flag[@]+"${flag[@]}"} "$here/case-mapping-diff.velt" -o "$work/case-$mode"
  "$work/case-$mode" > "$work/velt-$mode.txt"
  if cmp -s "$work/node.txt" "$work/velt-$mode.txt"; then
    echo "$mode: the same $(wc -l < "$work/node.txt") lines"
  else
    echo "$mode: differs"
    diff "$work/node.txt" "$work/velt-$mode.txt" | head -40
    exit 1
  fi
done
