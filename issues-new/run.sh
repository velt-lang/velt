#!/bin/bash
# run.sh <folder>: each program with $VELT, $V6 (0.6.0) and Node 22; output in <folder>/out/<name>
D=$(realpath $1); S=$(cd $(dirname $0); pwd); export D S
one(){ b=$1; o=$D/out/$b; mkdir -p $o; cd $D
VELT_RC_STATS=1 timeout -k 2 60 $VELT run $b.velt > $o/main 2>&1 </dev/null; echo "exit $?" >> $o/main
timeout -k 2 60 $V6 run $b.velt > $o/v6 2>&1 </dev/null; echo "exit $?" >> $o/v6
cp $b.velt $o/p.mts; timeout -k 2 10 node --no-warnings --experimental-transform-types --import $S/shim.mjs $o/p.mts > $o/node 2>&1 </dev/null; echo "exit $?" >> $o/node; rm -f $o/p.mts; }
export -f one; ls $D/*.velt | xargs -n1 basename -s .velt | xargs -P 4 -I{} bash -c "one {}"
