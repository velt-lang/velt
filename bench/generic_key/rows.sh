#!/usr/bin/env bash
# Generic key access rows: cachegrind instructions of `velt build --release` (the velt process)
# and of the built program, base and head each with its own release velt and std, one runtime.
# generic_key passes the proxy to the generic functions, which main cannot compile (an ICE).
# Usage: bash rows.sh <base-velt> <base-std> <head-velt> <head-std> <runtime.a> <out-dir>
set -uo pipefail
BV=$1; BS=$2; HV=$3; HS=$4; RT=$5; D=$6; mkdir -p "$D"; L=$D/rows.log; : > "$L"
here=$(cd "$(dirname "$0")" && pwd)
cg() { (setsid timeout 1800 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" \
    2>&1 >/dev/null | sed -n 's/.*I *refs: *//p' | tr -d ,); }
for s in base head; do
  V=$BV; export VELT_STD=$BS; [ $s = head ] && V=$HV && export VELT_STD=$HS
  export VELT_BUILD_CACHE=off VELT_THREADS=1 VELT_SUPPORT_LIB=$RT
  for n in generic_key generic_key_trap generic_key_plain; do
    f=$here/$n.velt
    rm -f "$D/$n-$s" "$D/$n-$s".*  # a build stamp left from an earlier run would skip the build
    echo "row build $n $s $(cg "$V" build --release "$f" -o "$D/$n-$s")" >> "$L"
    echo "row run $n $s $(cg "$D/$n-$s")" >> "$L"
    "$D/$n-$s" > "$D/$n-$s.out" 2>&1; echo "exit $n $s $? $(md5sum < "$D/$n-$s.out" | cut -c1-8)" >> "$L"
  done
done
echo ALL-DONE >> "$L"
