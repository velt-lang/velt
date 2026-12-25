#!/bin/bash
# tri.sh <file>: solver on, off, and on with every function type given the common error; Node where it can
f=$1; b=$(basename $f .velt); t=$(mktemp -d ${TMPDIR:-/tmp}/t.XXXX); cp $f $t/$b.velt; cp $f $t/$b.mts; cd $t
export VELT_STD=$KIT/std VELT_BUILD_CACHE=off VELT_DEBUG_ALLOC=1 VELT_RC_STATS=1
timeout 20 node --experimental-transform-types --no-warnings $b.mts > n 2> ne; echo "exit $?" >> n; grep -q "SyntaxError" ne && : > n
r() { VELT_HOME=$t/h$1 timeout 90 $KIT/velt run $b.velt > $1 2> $1.e; echo "exit $?" >> $1; }
r on & VELT_CAN_THROW=0 r off & VELT_COMMON_ERRORS=fns,promises,catch,keep,anycalls r all & wait
v() { if [ -s n ] && cmp -s n $1; then echo node; elif cmp -s off $1; then echo as-off; elif grep -q "ICE" $1.e; then echo "ICE:$(grep -m1 -o 'ICE.*' $1.e | cut -c1-120)"; elif grep -q "error:" $1.e; then echo "refused:$(grep -m1 -o 'error:.*' $1.e | cut -c1-90)"; else echo OTHER; fi; }
l=$(grep -h "debug-alloc:" *.e | head -1 | cut -c1-80); u=$(for x in on off all; do grep -o "blocks=[0-9]*/[0-9]*" $x.e | tail -1; done | tr '\n' ' ')
echo "$b on=$(v on) off=$(v off) all=$(v all) $u $l # $t"
