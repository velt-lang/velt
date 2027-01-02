#!/usr/bin/env bash
# A list page of 100 rows, drawn 1,000 times: as elements of velt/jsx (precompiled templates) and
# written to an output (docs/internals/contracts/jsx.md "Writing to an output"). Both print the
# length of what they drew, which has to be the same. Prints the instructions of each release
# build (cachegrind, which doesn't depend on how busy the machine is) and its size.
#
#   VELT=<velt> bench/jsx_written/run.sh
set -euo pipefail
cd "$(dirname "$0")"
VELT=${VELT:-velt}
OUT=$(mktemp -d)
for variant in elements written; do
  "$VELT" build --release "$variant.velt" -o "$OUT/$variant" >"$OUT/$variant.log" 2>&1 ||
    { cat "$OUT/$variant.log"; exit 1; }
  if grep -q 'debug build of the runtime' "$OUT/$variant.log"; then
    echo "the runtime is a debug build: cargo build --release -p velt_support" >&2
    exit 1
  fi
  printed=$(valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    "$OUT/$variant" 2>"$OUT/$variant.cg")
  count=$(sed -n 's/.*I *refs: *//p' "$OUT/$variant.cg")
  echo "$variant: $count instructions, $(wc -c <"$OUT/$variant") bytes, drew $printed characters"
done
rm -r "$OUT"
