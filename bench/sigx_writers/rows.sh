#!/bin/bash
# rows.sh: instructions per render (cachegrind, 2 renders - 1) of sigx's SSR walk and writers under
# the diff test's plugin configurations (main.ts), release build with main 5ce62ad95a's velt. Each
# HTML is compared with the walk's under the same configuration (and with Node's for config 0).
set -u
S=~/velt-build/s704; K=$S/kit; R=$S/rows; mkdir -p $R/out
V=${KITV:-$S/../s683/base-main/velt}
export VELT_ZIG=$HOME/.velt/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig
export VELT_STD=${KITSTD:-$S/std-main/std} VELT_HOME=${KITHOME:-$S/vhome}
cp $S/kitfiles/main.ts $S/kitfiles/writers.ts $K/experiments/velt-fast/
cp $S/kitfiles/packs-${PACKS:-real}.ts $K/experiments/velt-fast/packs.ts
cd $K
timeout 3000 $V build experiments/velt-fast/main.ts --release -o $R/main > $R/build.txt 2>&1
echo "build exit=$?"; grep -E ": error:|debug build of the runtime" $R/build.txt | head
one() { # scenario variant config renders
  setsid timeout 7000 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    $R/main $R/out $1 $4 $2 $3 > $R/cg-$1-$2-$3-$4.txt 2>&1 < /dev/null
  grep -E 'I *refs' $R/cg-$1-$2-$3-$4.txt | tr -d ',' | sed 's/.*refs: *//'
}
row() { # scenario variant config
  local a b; a=$(one $1 $2 $3 1); b=$(one $1 $2 $3 2)
  local same=walk-n/a
  [ -f $R/out/walk-$3-$1.html ] && { cmp -s $R/out/walk-$3-$1.html $R/out/$2-$3-$1.html && same=same-as-walk || same=DIFF-FROM-WALK; }
  local node=; [ $3 = 0 ] && { cmp -s experiments/velt/out/node/$1.html $R/out/$2-$3-$1.html && node=same-as-node || node=DIFF-FROM-NODE; }
  echo "$1 $2 config=$3 per-render=$((b - a)) $same $node"
}
# Every walk first (the writers' HTML is compared with it), then the writers, JOBS at a time.
export S K R; JOBS=${JOBS:-4}
for v in walk writers; do
  for sc in large-table-1k deep-tree; do
    for c in 0 1 2 3; do
      while [ $(jobs -rp | wc -l) -ge $JOBS ]; do wait -n; done
      row $sc $v $c > $R/row-$sc-$v-$c.txt &
    done
  done
  wait
done
for sc in large-table-1k deep-tree; do for v in walk writers; do for c in 0 1 2 3; do cat $R/row-$sc-$v-$c.txt; done; done; done
echo ROWS-END
