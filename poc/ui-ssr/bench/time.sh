#!/usr/bin/env bash
# Time of one render, processes interleaved. usage: time.sh [rounds]
set -euo pipefail
cd "$(dirname "$0")/../out"
export NODE_ENV=production
for r in $(seq "${1:-3}"); do
  while read -r s n; do
    [[ " ${SHAPES:-list small-page large-table-1k deep-tree} " == *" $s "* ]] || continue
    for how in ${HOWS:-hand ui}; do ./bench $how $s time $n; done
    if [ $s = list ]; then node node/list.mjs time $n; else node node/shapes.mjs $s time $n; fi
  done <<'L'
list 2000
small-page 10000
large-table-1k 300
deep-tree 7
L
done | sort | awk '{k=$2" "$1; m[k]=m[k]" "$4; if(!(k in b)||$6+0<b[k]+0) b[k]=$6} END{for(k in m) print k, "medians", m[k], "best", b[k]}' | sort
