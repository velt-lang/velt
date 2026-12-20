#!/bin/bash
# measure.sh: #379 option-B prototype numbers on the builder.
#  1. warm wall time, ms per render, interleaved per scenario: Node 22 (unchanged sigx, main3n.mjs),
#     Velt base (sigx's walk), Velt fast (writers), 3 rounds each, same render/warmup counts
#  2. instructions per render (cachegrind, 2 renders - 1 render) of Velt base and fast
# Log: measure.log (raw lines; ms rows as "<variant> <scenario> ms/render <x>").
set -u
S=~/velt-build/s665; O=$S/mout; mkdir -p $O
export PATH=~/velt-build/s611/node22/node-v22.24.0-linux-x64/bin:$PATH
echo "load: $(uptime)"
for a in "small-page 2000 500" "large-table-1k 100 30" "large-table 20 5" "deep-tree 5 2"; do
  set -- $a
  for round in 1 2 3; do
    timeout 900 node $S/main3n.mjs $O $1 $2 base $3 | sed "s/^/node r$round /"
    for v in base fast; do
      timeout 900 $S/main3 $O $1 $2 $v $3 | sed "s/^/velt r$round /"
    done
  done
done
echo "== instructions"
for sc in small-page large-table-1k large-table deep-tree; do
  for v in base fast; do
    for n in 1 2; do
      setsid timeout 3000 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
        $S/main3 $O $sc $n $v 0 > $O/cg-$v-$sc-$n.txt 2>&1 < /dev/null
      echo "cg $sc $v renders=$n $(grep -E 'I *refs' $O/cg-$v-$sc-$n.txt | tr -d ',' | sed 's/.*refs: *//')"
    done
  done
done
echo MEASURE-END
