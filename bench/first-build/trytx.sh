# trytx.sh <side> <text|-> <program>...: the passes of each server's first build from the start this text leaves (- : the compiler's own)
. /home/user/b9/env.sh; N=$1; TX=$2; shift 2; V=$D/pk/$N/bin; export VELT_CACHE_WARM=off HOME=$D/tmp/tx-$N-$(basename $TX .velt)
[ "$TX" = - ] || export ZZTEXT=$TX
if [ ! -d $HOME ]; then cp -a $D/h-$N-w $HOME; cd $D/T/h1/examples; ZZ=1 $V/velt cache warm-packages > $HOME/log 2>&1; grep -E "ZZ|ahead|error" $HOME/log | head -12 | cut -c1-300; fi
unset ZZTEXT; cd $D/T/h1/examples; H=$HOME
for p in "$@"; do export HOME=$H-run; [ -d $HOME ] && mv $HOME $D/tmp/old-$$-$p; cp -a $H $HOME; echo "== $(basename $TX) $p"; VELT_BUILD_STAMP=off VELT_LOWER_PROFILE=1 $V/velt build $p.velt -o $D/tr/tx-$p --timings 2>&1 | grep -E "grew|without its|pass [0-9]: [0-9.]+ ms|functions from|^velt: (sema|lower|total)" | sed 's/ClosedCycles.*//' | cut -c1-260; done
