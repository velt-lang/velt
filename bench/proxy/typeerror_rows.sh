#!/usr/bin/env bash
# #3917 rows: cachegrind instructions of `velt build --release` (the velt process) and of the
# built programs, base and head each with its own release velt, runtime and std.
# Usage: bash typeerror_rows.sh <base-tree> <head-tree> <out-dir>
# (each tree built with `cargo build --release -p veltc --bin velt -p velt_rt -p velt_rt_shared`).
set -uo pipefail
BASE=$1; HEAD=$2; D=$3; mkdir -p "$D"; L=$D/rows.log; : > "$L"
cg() { (setsid timeout 1800 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" \
    2>&1 >/dev/null | sed -n 's/.*I *refs: *//p' | tr -d ,); }
progs="methods:bench/proxy/proxy_array_methods.velt get:bench/proxy/proxy_get.ts signal:bench/proxy/proxy_signal.velt pcall:bench/compile/node_misc/proxy_call_loop.velt acall:bench/compile/node_misc/any_call_loop.velt hello:tests/golden/m1/hello.velt"
for s in base head; do
  T=$BASE; [ $s = head ] && T=$HEAD
  V=$T/target/release/velt
  export VELT_STD=$T/std VELT_BUILD_CACHE=off VELT_THREADS=1 VELT_RT_LIB=$T/target/release/libvelt_rt.a
  for pr in $progs; do
    n=${pr%%:*}; f=$HEAD/${pr#*:}
    (cd "$T" && timeout 1800 "$V" build --release "$f" -o "$D/$n-$s") > "$D/$n-$s.build.txt" 2>&1 || echo "build-fail $n $s" >> "$L"
    echo "row build $n $s $(cd "$T" && cg "$V" build --release "$f" -o "$D/$n-$s-2")" >> "$L"
    case $n in
      get) for m in proxy plain; do
             echo "row run get-$m-100000 $s $(cg "$D/get-$s" 100000 $m)" >> "$L"; done ;;
      *) echo "row run $n $s $(cg "$D/$n-$s")" >> "$L"
         "$D/$n-$s" > "$D/$n-$s.out" 2>&1; echo "exit $n $s $? $(md5sum < "$D/$n-$s.out" | cut -c1-8)" >> "$L" ;;
    esac
  done
done
echo ALL-DONE >> "$L"
