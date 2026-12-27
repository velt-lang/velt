#!/bin/bash
# rows.sh <compiler> <program> <args...>: instructions of the program with each std of $STDS (first: the base)
cd /home/user/w/rb; export VELT_ZIG=$(cat ../zigpath) VELT_HOME=/home/user/w/ab/home; v=$1; p=$2; b=$(basename $p .velt); shift 2
STDS=${STDS:-rwa rold reng}
for t in $STDS; do [ -n "$KEEP" ] && [ -x R$t-$b ] || { VELT_STD=/home/user/w/$t/std VELT_BUILD_CACHE=/home/user/w/rb/c-$t $v build ${MODE---release} $p -o R$t-$b >R$t-$b.err 2>&1 || { echo "$t build failed"; head -5 R$t-$b.err; }; }; done
for a in "${@:-}"; do for t in $STDS; do (valgrind --tool=callgrind --callgrind-out-file=/dev/null ./R$t-$b $a 2>&1 >o.$t.$b.$a | grep -oE "Collected : [0-9]+" | cut -d' ' -f3 > i.$t.$b.$a) & done; wait
r=; o=; f=${STDS%% *}; for t in $STDS; do i=$(cat i.$t.$b.$a); [ $t = $f ] && z=$i; r="$r $t $(awk "BEGIN{printf \"%.1fM %+.1f%%\",$i/1e6,($i/$z-1)*100}")"; cmp -s o.$f.$b.$a o.$t.$b.$a || o=DIFFERENT; done; echo "$b $a $r $o"; done
