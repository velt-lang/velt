#!/bin/bash
set -euo pipefail
cd "$D/runs"
export VELT_THREADS=1
for arm in base wide; do
    f=chan_wake-$arm
    timeout -k5 600 valgrind --tool=cachegrind --cache-sim=yes --cachegrind-out-file="$f.mem" \
        "./$f" > "$f.mem.out" 2> "$f.mem.log"
    cmp "$f.mem.out" chan_wake-base.txt
    grep -E '[ID] +refs:' "$f.mem.log"
done
