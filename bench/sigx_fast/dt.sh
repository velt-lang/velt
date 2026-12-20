#!/bin/bash
# dt.sh <cases> <seed>: the fast-path diff test (difftest.tsx) on Velt (walk vs fast vs mixed, one
# binary) and the same cases' walk on Node 22; the per-case hash lines must match. Log: dt.log.
set -u
S=~/velt-build/s665; K=$S/sx
export VELT_STD=/home/andy/velt/branches/s643-prev/std VELT_HOME=$S/phome
cp $S/fast.ts $S/difftest.tsx $S/velt-text-shim.ts $K/experiments/velt-real/
cd $K
timeout 3000 ~/velt-build/s643/prev/bin/velt build experiments/velt-real/difftest.tsx --release -o $S/difftest > $S/difftest-build.txt 2>&1
echo "velt build exit=$?"
grep -E "^error" -A8 $S/difftest-build.txt | head -40
export PATH=~/velt-build/s611/node22/node-v22.24.0-linux-x64/bin:$PATH
node $S/buildd.mjs && echo "node bundle ok"
timeout 1800 $S/difftest $1 $2 velt ${3:-} > $S/dt-velt.txt 2>&1; echo "velt run exit=$?"
timeout 1800 node $S/difftest.mjs $1 $2 node ${3:-} > $S/dt-node.txt 2>&1; echo "node run exit=$?"
grep -E "^MISMATCH|^  |^mismatches|panic" $S/dt-velt.txt | head -20
tail -1 $S/dt-node.txt
diff <(grep "^case" $S/dt-velt.txt) <(grep "^case" $S/dt-node.txt) > $S/dt-diff.txt && echo "velt walk == node walk on every case ($(grep -c "^case" $S/dt-node.txt) cases)" || { echo "VELT/NODE DIFFER: $(grep -c "^<" $S/dt-diff.txt) cases"; head -6 $S/dt-diff.txt; }
echo DT-END
