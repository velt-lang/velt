#!/usr/bin/env bash
# Compares the language-sensitive case mappings (`toLocaleUpperCase` / `toLocaleLowerCase`) of
# every code point, alone and in context, and the languages of locale tags, with Node's (#4083):
# runs scripts/locale-case-diff.velt built with `velt` (debug and --release) and in Node, and
# prints the differences. The tables are Unicode 17.0's, so Node must be 22.23 or newer.
#
#   scripts/locale-case-diff.sh <velt> <node> <work dir>
set -euo pipefail
velt=$1 node=$2 work=$3
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$work"
"$node" -p '`${process.version}, Unicode ${process.versions.unicode}`'
cp "$here/locale-case-diff.velt" "$work/locale.ts"
"$node" --experimental-strip-types --no-warnings "$work/locale.ts" > "$work/node.txt"
for mode in debug release; do
  flag=()
  [ $mode = debug ] || flag=(--release)
  "$velt" build ${flag[@]+"${flag[@]}"} "$here/locale-case-diff.velt" -o "$work/locale-$mode"
  "$work/locale-$mode" > "$work/velt-$mode.txt"
  if cmp -s "$work/node.txt" "$work/velt-$mode.txt"; then
    echo "$mode: the same $(wc -l < "$work/node.txt") lines"
  else
    echo "$mode: differs"
    diff "$work/node.txt" "$work/velt-$mode.txt" | head -40
    exit 1
  fi
done
