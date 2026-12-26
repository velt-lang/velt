#!/bin/bash
# run.sh <sha>: each probe in debug and release, against Node
d=/tmp/c868/v/$1; export VELT_STD=$d/std VELT_HOME=/tmp/c868/rev/home NO_COLOR=1 VELT_ZIG=$(cat /tmp/c868/zigpath) VELT_BUILD_CACHE=/tmp/c868/rev/cache-$1
cd /tmp/c868/rev; mkdir -p out-$1
one() { n=$1; m=$2; o=out-$S/$n-$m; f=""; [ $m = release ] && f=--release; $V build $f $n.velt -o $o.exe > $o.build 2>&1 || { echo "== $n $m NOT BUILT"; grep -A3 error $o.build | head -12; return; }
 for t in 1 8; do e=""; [ $m = debug ] && e="VELT_DEBUG_ALLOC=1"; env $e VELT_THREADS=$t timeout 40 $o.exe > $o-$t.txt 2> $o-$t.err </dev/null; c=$?; echo "== $n $m threads $t exit $c $(grep -m1 -E 'debug-alloc|debug-cells|panic' $o-$t.err | cut -c1-200)"; diff $n.node $o-$t.txt | grep '^[<>]' | cut -c1-150; done; }
export -f one; export S=$1 V=$d/velt
for n in done held left leftheld three parts prom promheld later; do for m in debug release; do echo "$n $m"; done; done | xargs -P3 -L1 bash -c 'one $0 $1 > out-$S/$0-$1.res 2>&1'
cat out-$1/*.res
