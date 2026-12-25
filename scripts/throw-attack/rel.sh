#!/bin/bash
# rel.sh <file>: release, and by units (in memory), solver on; exact and with the common error; against Node
f=$1; b=$(basename $f .velt); t=$(mktemp -d ${TMPDIR:-/tmp}/R.XXXX); cp $f $t/$b.velt; cp $f $t/$b.mts; cd $t
export VELT_STD=$KIT/std VELT_BUILD_CACHE=off VELT_ZIG=$ZIG VELT_HOME=$t/h VELT_RC_STATS=1
node --experimental-transform-types --no-warnings $b.mts > n 2>/dev/null; echo "exit $?" >> n; o=""
A=fns,promises,catch,keep,anycalls
timeout 100 $KIT/velt run --release $b.velt > r 2> r.e; echo "exit $?" >> r
VELT_COMMON_ERRORS=$A timeout 100 $KIT/velt run --release $b.velt > ra 2> ra.e; echo "exit $?" >> ra
VELT_UNITS=2 timeout 100 $KIT/velt run $b.velt > u 2> u.e; echo "exit $?" >> u
for x in r ra u; do cmp -s n $x && o="$o $x=node" || o="$o $x=$(grep -m1 -oE 'ICE.*|error:.*' $x.e | cut -c1-100 || echo OTHER)"; done; echo "$b$o # $t"
