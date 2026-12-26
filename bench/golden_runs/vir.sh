#!/bin/bash
# vir.sh <tree> <label> <common> <canthrow> <program>...: hash of each program's VIR; same file name and own cache per setting
S=/PATH/TO/SCRATCH
. $S/env.sh; t=$1 l=$2 a=$3 b=$4; shift 4; cfg $t default
export VELT_STD=/home/user/branches/$t/std VELT_HOME=$S/p3/$t-home-$l VELT_BUILD_CACHE=$S/p3/$t-cache-$l
mkdir -p $S/p3/$t-$l $VELT_HOME $VELT_BUILD_CACHE; cd $S/p3/$t-$l
[ $a != - ] && export VELT_COMMON_ERRORS=$a; [ $b != - ] && export VELT_CAN_THROW=$b
for m in "$@"; do cp $S/one/$m.velt .; timeout 60 $T/target/debug/velt build --emit=vir $m.velt > $m.vir 2>$m.err; echo "$m $l rc $? lines $(wc -l < $m.vir) sha $(sha1sum < $m.vir | cut -c1-8)"; done
