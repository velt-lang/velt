# atk.sh <vb>: the attacks, built debug and release with a debug velt, under the checking allocator
cd /root/r/t; export VB=/root/r/vb/$1/velt VH=/root/r/vh-$1
for p in ${P:-atk atklit recs}; do for m in "" --release; do bash /root/r/v.sh build $m -o /root/r/t/$1-$p$m $p.velt > /root/r/t/$1-$p$m.log 2>&1 || tail -3 /root/r/t/$1-$p$m.log; done; done
for p in ${P:-atk atklit recs}; do for m in "" --release; do for t in 1 3 4; do
 VELT_DEBUG_ALLOC=1 ROUNDS=150 VELT_THREADS=$t timeout 60 ./$1-$p$m > o-$1 2> e-$1; c=$?; echo "$p $m threads $t: exit $c, $(tail -1 o-$1 | cut -c1-40) $(grep -c 'debug-alloc' e-$1) reports $(grep -m1 -E 'debug-alloc|panic' e-$1 | cut -c1-150)"; done; done; done
