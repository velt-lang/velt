# latk.sh <vb> <prog>..
cd /root/r/t; v=$1; shift; export VB=/root/r/vb/$v/velt VH=/root/r/vh-$v
for p in $*; do for m in "" --release; do bash /root/r/v.sh build $m -o ./$v-$p$m $p.velt > $v-$p$m.log 2>&1 || head -12 $v-$p$m.log; 
for t in 1 3 4 8; do VELT_DEBUG_ALLOC=1 VELT_RC_STATS=1 VELT_THREADS=$t timeout 60 ./$v-$p$m > o-$v 2> e-$v; c=$?; echo "$p $m threads $t: exit $c, $(tail -1 o-$v | cut -c1-40) $(grep -o 'blocks=.*' e-$v) $(grep -m1 -E 'debug-alloc|panic' e-$v | cut -c1-150)"; done; done; done
