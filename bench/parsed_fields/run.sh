#!/usr/bin/env bash
# Instructions per read of a field of a parsed object through a view of it (cachegrind), for each
# mode of field_reads.velt: the difference between 400 and 200 rounds of 1,000 reads, per read.
#   bench/parsed_fields/run.sh <velt> [build flags]
set -euo pipefail
velt=$1
shift
dir=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
"$velt" build "$@" "$dir/field_reads.velt" -o "$tmp/reads" >/dev/null
count() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$tmp/reads" "$1" "$2" 2>&1 |
    sed -n 's/.*I *refs: *//p' | tr -d ','
}
for mode in same turns missing text null far shared; do
  a=$(count "$mode" 200)
  b=$(count "$mode" 400)
  echo "$mode: $(((b - a) / 200000)) instructions per read"
done
