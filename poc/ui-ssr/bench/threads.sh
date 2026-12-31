#!/usr/bin/env bash
# Renders per second on 1 to 4 threads, no HTTP.
cd "$(dirname "$0")/../out"
export VELT_THREADS=4
while read -r s n; do for h in ${HOWS:-hand ui}; do for t in 1 2 4; do ./bench $h $s threads $t $n; done; done; done <<'L'
list 8000
small-page 300000
large-table-1k 1500
deep-tree 5
L
