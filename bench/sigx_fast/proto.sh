#!/bin/bash
# proto.sh: build the #379 option-B prototype (kit copy ~/velt-build/s665/sx, hook.py, fast.ts,
# main3.ts) with the preview velt, then check every scenario x {base, fast, mixed} byte for byte
# against Node's HTML (experiments/velt/out/node). Log: proto.log.
set -u
S=~/velt-build/s665; K=$S/sx; O=$S/pout
V=~/velt-build/s643/prev/bin/velt
export VELT_STD=/home/andy/velt/branches/s643-prev/std VELT_HOME=$S/phome
mkdir -p $O
cp $S/fast.ts $S/main3.ts $K/experiments/velt-real/
python3 $S/hook.py $K || exit 1
python3 $S/hook2.py $K || exit 1
python3 $S/hook3.py $K || exit 1
cd $K
t0=$(date +%s)
timeout 3000 $V build experiments/velt-real/main3.ts ${REL---release} -o $S/main3 > $S/main3-build.txt 2>&1
echo "build exit=$? secs=$(($(date +%s) - t0))"
grep -E "^error" -A8 $S/main3-build.txt | head -40
for sc in small-page large-table-1k large-table deep-tree; do
  for v in base fast mixed; do
    timeout 600 $S/main3 $O $sc 1 $v > $O/run-$v-$sc.txt 2>&1
    ex=$?
    same=$(cmp -s $K/experiments/velt/out/node/$sc.html $O/$v-$sc.html && echo same-as-node || echo DIFF-FROM-NODE)
    echo "$sc $v exit=$ex $same $(cat $O/run-$v-$sc.txt | tail -1)"
  done
done
echo PROTO-END
