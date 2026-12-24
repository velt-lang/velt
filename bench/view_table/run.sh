#!/usr/bin/env bash
# The table of live views (std/lang/hooks/views.velt): what converting fresh arrays to a view
# type costs, by cachegrind instructions (VELT_THREADS=1), built by two compilers (or one
# compiler with two std trees, through wrapper scripts that set VELT_STD):
#
#   bench/view_table/run.sh <base velt> <head velt>
#
# fresh_views: 1,000 fresh arrays converted while another view lives; jsx_child_view: sigx's
# normalizeChildren of an `any` held as a JSX child union, 1,000 rounds. Builds go to $WORK
# (default: a new temporary directory).
set -euo pipefail
base=$1
head=$2
here=$(cd "$(dirname "$0")" && pwd)
WORK=${WORK:-$(mktemp -d)}
mkdir -p "$WORK"
for p in fresh_views jsx_child_view; do
  declare -A instr=()
  for side in base head; do
    velt=$base
    [ "$side" = head ] && velt=$head
    "$velt" build "$here/$p.velt" --release -o "$WORK/$p-$side" >"$WORK/$p-$side.build.txt" 2>&1
    instr[$side]=$(VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no \
      --cachegrind-out-file=/dev/null "$WORK/$p-$side" 2>&1 >/dev/null |
      grep -E 'I *refs' | tr -d ',' | sed 's/.*refs: *//')
  done
  awk -v p="$p" -v b="${instr[base]}" -v h="${instr[head]}" \
    'BEGIN { printf "%s base=%d head=%d change=%+.2f%%\n", p, b, h, (h - b) * 100 / b }'
done
