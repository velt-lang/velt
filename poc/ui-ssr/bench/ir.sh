#!/usr/bin/env bash
# Instructions of one render: cachegrind at n2 renders minus n1.
set -euo pipefail
cd "$(dirname "$0")/../out"
one() { # how shape n
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null ${BENCH:-./bench} $1 $2 count $3 2>&1 | awk '/I +refs/{gsub(",","",$NF); print $NF}'
}
export VELT_THREADS=1
while read -r s a b; do
  [[ " ${SHAPES:-list small-page large-table-1k deep-tree} " == *" $s "* ]] || continue
  for how in ${HOWS:-hand ui}; do
    ( x=$(one $how $s $a); y=$(one $how $s $b); echo "$s $how $(( (y - x) / (b - a) ))" ) &
  done; wait
done <<'L'
list 20 120
small-page 100 600
large-table-1k 2 12
deep-tree 1 2
L
