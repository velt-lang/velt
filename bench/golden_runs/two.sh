#!/bin/bash
# two.sh <name>...: Node 22 and r4e's new head
S=/PATH/TO/SCRATCH
. $S/env.sh; GEN=-nine cfg r4e default; export VELT_STD=/home/user/branches/r4e/std; cd $S/one; ulimit -c 0
for m in "$@"; do cp $m.velt $m.mts; echo "$m node: $(timeout 20 node --experimental-transform-types --no-warnings $m.mts 2>&1 | tr '\n' '|' | cut -c1-160)"; timeout 60 $T/target/debug/velt run $m.velt > $m.out 2>&1; r=$?; echo "$m velt: $(grep -av '^$\|note: run\|panicked at' $m.out | tr '\n' '|' | cut -c1-260) rc $r"; done
