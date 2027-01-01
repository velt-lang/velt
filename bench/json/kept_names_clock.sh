#!/usr/bin/env bash
# Wall time of one row of bench/json/kept_names.velt for programs already built (kept_names_ab.sh
# leaves them in its WORKDIR): ROUNDS rounds, the programs in turn in each round, then the best and
# the middle time of each in ms. Give the base twice (a copy made at the same time as the others) to
# see the noise.
#
#   bench/json/kept_names_clock.sh ROW ROUNDS PROGRAM...
set -euo pipefail
row=$1
rounds=$2
shift 2
export VELT_THREADS=1
tmp=$(mktemp -d)
for _ in $(seq "$rounds"); do
  i=0
  for p in "$@"; do
    i=$((i + 1))
    t0=$(date +%s%N)
    "$p" "$row" >/dev/null
    t1=$(date +%s%N)
    echo $(((t1 - t0) / 1000)) >>"$tmp/$i"
  done
done
i=0
for p in "$@"; do
  i=$((i + 1))
  sort -n "$tmp/$i" | awk -v p="$p" -v row="$row" '{a[NR] = $1} END {
    printf "%s %s\tbest %.2f ms\tmiddle %.2f ms\n", row, p, a[1] / 1000, a[int((NR + 1) / 2)] / 1000 }'
done
