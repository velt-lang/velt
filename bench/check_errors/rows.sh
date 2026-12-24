#!/usr/bin/env bash
# What it costs that a run-time check's TypeError leaves a function (#5594, design B): each program
# here built twice with one release `velt`, without and with VELT_PROTO=1, then instructions
# (cachegrind) and wall time (best and median of 15, interleaved; `copy`: the base again, the noise).
#
# Usage: bench/check_errors/rows.sh <release velt> <out dir>   (VELT_ZIG: the pinned zig)
set -euo pipefail
velt=$1 out=$2 here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
export VELT_BUILD_CACHE=off VELT_THREADS=1 VELT_STD=${VELT_STD:-$here/../../std}
for f in "$here"/*.velt; do
    n=$(basename "$f" .velt)
    VELT_HOME=$out/home-base "$velt" build --release "$f" -o "$out/$n.base"
    VELT_HOME=$out/home-on VELT_PROTO=1 "$velt" build --release "$f" -o "$out/$n.on"
    cp "$out/$n.base" "$out/$n.copy"
    for m in base on; do
        echo "$n $m $(valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
            "$out/$n.$m" 2>&1 >/dev/null | grep -o 'I *refs.*')"
    done
done
python3 "$here/wall.py" "$out"/*.base
