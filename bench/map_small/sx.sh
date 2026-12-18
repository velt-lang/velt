#!/bin/bash
# sigx's real server renderer, before and after the small-maps std change: the stack's release
# velt with its std (base) and with the same std plus the branch's map files (head); each built
# --release, each scenario rendered once under cachegrind, HTML compared with Node's.
set -u
S=${WORK:-~/velt-build/small-maps}; X=${SIGX_STACK:-~/velt-build/sigx}; ST=${STACK:-~/velt/branches/sigx-stack}; W=${TREE:-$PWD}
R=$S/sx; L=$R/sx.log; mkdir -p $R; : > $L
V=$X/rel/release/velt
rm -rf $R/stdhead; mkdir -p $R/stdhead; cp -r $ST/std $R/stdhead/
(cd $R/stdhead && git -C $W diff origin/main -- std | patch -p1 > $R/patch.txt 2>&1); echo "patch exit=$? $(grep -c FAILED $R/patch.txt) failed hunks (the imports, fixed below)" >> $L
# The stack's std predates main's `mapRehash`: its import lines differ.
T=$R/stdhead/std/lang/map/table.velt; M=$R/stdhead/std/prelude/map.velt
sed -i 's|^import { INITIAL_SLOTS, MAX_ENTRIES, POS_MASK } from "velt/lang/map/layout";|import { FIB, INITIAL_SLOTS, MAX_ENTRIES, POS_MASK, SMALL } from "velt/lang/map/layout";|; s|^  arrayWithCapacity,$|  arrayWithCapacity,\n  hash,|' $T
sed -i '/^  mapCompact,$/d; /^  mapResize,$/d; s|^  mapRemoveSlot,$|  mapRemoveSlot,\n  mapTidy,|' $M
diff -r $ST/std $R/stdhead/std > $R/stdhead.diff; echo "stdhead differs in $(grep -c '^diff' $R/stdhead.diff) files" >> $L
cd $X/sigx
for side in base head; do
  std=$ST/std; [ $side = head ] && std=$R/stdhead/std
  o=experiments/velt-real/out/sm-$side; rm -rf $o; mkdir -p $o
  VELT_STD=$std VELT_HOME=$R/home-$side timeout 3600 $V build experiments/velt-real/main.ts --release -o $o/main > $R/build-$side.txt 2>&1; echo "$side build exit=$?" >> $L
  for sc in small-page large-table-1k large-table deep-tree; do
    setsid timeout 3000 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null $o/main $o 1 $sc > $R/cg-$side-$sc.txt 2>&1; echo "exit=$?" >> $R/cg-$side-$sc.txt
    same=$(cmp -s experiments/velt/out/node/$sc.html $o/$sc.html && echo same-as-node || echo DIFF-FROM-NODE)
    echo "$sc $side $(grep -E 'I *refs' $R/cg-$side-$sc.txt | tr -d ',' | sed 's/.*refs: *//') $same $(grep exit= $R/cg-$side-$sc.txt)" >> $L
  done
  ( ulimit -v 16000000; VELT_DEBUG_ALLOC=1 timeout 1800 $o/main $o 1 small-page large-table-1k > $R/alloc-$side.txt 2>&1 ); echo "$side alloc exit=$? $(grep -iE 'debug-alloc|leak' $R/alloc-$side.txt | head -2 | cut -c1-200 | tr '\n' ' ')" >> $L
done
echo SX-END >> $L
