#!/bin/bash
# dt.sh <cases> <seed> [noslot]: the writers' diff test (difftest.tsx) on Velt (walk vs writers vs
# mixed, four plugin configurations, one binary) and the same cases' walk on Node 22; the per-case
# hash lines must match. Velt: the release velt of main 5ce62ad95a with that commit's std.
set -u
S=~/velt-build/s704; K=$S/kit
V=${KITV:-$S/../s683/base-main/velt}
export VELT_ZIG=$HOME/.velt/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig
export VELT_STD=${KITSTD:-$S/std-main/std} VELT_HOME=${KITHOME:-$S/vhome}
[ -d $S/std-main/std ] || { mkdir -p $S/std-main && git -C ~/velt/main archive 5ce62ad95a std | tar -xm -C $S/std-main; }
mkdir -p $K/experiments/velt-fast
cp $S/kitfiles/writers.ts $S/kitfiles/difftest.tsx $S/kitfiles/main.ts $S/kitfiles/velt-text-shim.ts $K/experiments/velt-fast/
cp $S/kitfiles/packs-${PACKS:-none}.ts $K/experiments/velt-fast/packs.ts
bash $S/kitfiles/kit-stubs.sh
cd $K
t0=$(date +%s)
timeout 3000 $V build experiments/velt-fast/difftest.tsx --release -o $S/difftest > $S/difftest-build.txt 2>&1
rc=$?; echo "velt build exit=$rc secs=$(($(date +%s) - t0))"; [ $rc = 0 ] || { grep error -A7 $S/difftest-build.txt | head -40; echo DT-END; exit 1; }
grep -E "^error|panicked|ICE" -A8 $S/difftest-build.txt | head -40
export PATH=~/velt-build/s611/node22/node-v22.24.0-linux-x64/bin:$PATH
node $S/kitfiles/buildd.mjs && echo "node bundle ok"
# The random cases in 6 ranges side by side; a range that panics goes on after the case it ended on.
range() { local f=$1 t=$2 o=$S/dt-velt.$1 n; : > $o
  while [ $f -lt $t ]; do
    timeout 900 $S/difftest $C $SEED velt $NS from=$f to=$t > $o.part 2>&1; local rc=$?
    cat $o.part >> $o; [ $rc = 0 ] && break
    n=$(grep "^case" $o.part | tail -1 | awk '{print $2}'); [ -n "$n" ] || n=$f
    [ $(grep -c "^case $n " $o.part) = 4 ] && n=$((n + 1)); echo "PANIC-AT case $n rc=$rc" >> $o; f=$((n + 1))
  done; }
C=$1; SEED=$2; NS=${3:-}; T=$((C + 4)); Q=$(( (C + 5) / 6 ))
range 0 4 & for k in 0 1 2 3 4 5; do a=$((4 + k * Q)); b=$((a + Q)); [ $b -gt $T ] && b=$T; [ $a -lt $T ] && range $a $b & done; range $T $((T + 2)) & wait
for a in 0 $(for k in 0 1 2 3 4 5; do echo $((4 + k * Q)); done) $T; do cat $S/dt-velt.$a 2>/dev/null; done > $S/dt-velt.txt; echo "velt run: $(grep -c PANIC-AT $S/dt-velt.txt) cases panicked"
timeout 1800 node $S/difftest.mjs $1 $2 node ${3:-} > $S/dt-node.txt 2>&1; echo "node run exit=$?"
grep -E "^MISMATCH|^  |^mismatches|^claimed|panic|PANIC" $S/dt-velt.txt | head -20
tail -3 $S/dt-node.txt
diff <(grep "^case" $S/dt-velt.txt) <(grep "^case" $S/dt-node.txt) > $S/dt-diff.txt && echo "velt walk == node walk on every case ($(grep -c "^case" $S/dt-node.txt) case x config lines)" || { echo "VELT/NODE DIFFER: $(grep -c "^<" $S/dt-diff.txt) lines"; head -6 $S/dt-diff.txt; }
echo DT-END
