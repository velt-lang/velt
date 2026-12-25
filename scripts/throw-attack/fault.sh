#!/bin/bash
# fault.sh "<n> <file>": does the program notice fault n (0: none)?
set -- $1; n=$1; f=$2; b=$(basename $f .velt); t=$(mktemp -d ${TMPDIR:-/tmp}/F.XXXX); cp $f $t/$b.velt; cp $f $t/$b.mts; cd $t
node --experimental-transform-types --no-warnings $b.mts > n 2>/dev/null; echo "exit $?" >> n
FAULT=$n VELT_STD=$KIT/std VELT_HOME=$t/h VELT_BUILD_CACHE=off timeout 60 $KIT/velt run $b.velt > v 2> e; echo "exit $?" >> v
if cmp -s n v; then r=unnoticed; elif grep -q ICE e; then r=ICE; elif grep -q "error:" e; then r=refused; else r=wrong-output; fi; echo "$n $r $b"
