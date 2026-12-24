#!/bin/bash
# sigx with the record rest change: the stack's commit b47e3dcf27 plus 1dd6f48756, release velt
# and its std; each scenario rendered once under cachegrind, HTML compared with Node's.
set -u
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
S=${WORK:-~/velt-build/record-rest}; X=${SIGX_STACK:-~/velt-build/sigx}; T=${STACK_TREE:-~/velt/branches/sigx-stack}; R=$S/sxrr; L=$R/sx.log; mkdir -p $R; : > $L
V=$S/relsx/release/velt
cd $X/sigx
o=experiments/velt-real/out/rr-head; rm -rf $o; mkdir -p $o
VELT_STD=$T/std VELT_HOME=$R/home timeout 3600 $V build experiments/velt-real/main.ts --release -o $o/main > $R/build.txt 2>&1; echo "build exit=$?" >> $L
for sc in small-page large-table-1k large-table deep-tree; do
  setsid timeout 3000 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null $o/main $o 1 $sc > $R/cg-$sc.txt 2>&1 < /dev/null; echo "exit=$?" >> $R/cg-$sc.txt
  same=$(cmp -s experiments/velt/out/node/$sc.html $o/$sc.html && echo same-as-node || echo DIFF-FROM-NODE)
  echo "$sc head $(grep -E 'I *refs' $R/cg-$sc.txt | tr -d ',' | sed 's/.*refs: *//') $same $(grep exit= $R/cg-$sc.txt)" >> $L
done
( ulimit -v 16000000; VELT_DEBUG_ALLOC=1 timeout 1800 $o/main $o 1 small-page large-table-1k > $R/alloc.txt 2>&1 < /dev/null ); echo "alloc exit=$? $(grep -ciE 'debug-alloc|leak' $R/alloc.txt) alloc lines" >> $L
echo SX-END >> $L
