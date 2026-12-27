#!/bin/bash
# why.sh <program>...: bodies of std checked, and where the first any and the member slots come from
cd /home/user/w/fbd/hello; export VELT_ZIG=$(cat /home/user/w/zigpath) VELT_HOME=/home/user/w/fbd/home VELT_STD=${S:-/home/user/w/rre/std}
for p in "$@"; do d=$(mktemp -d /tmp/cc.XXXX); f=/tmp/w-$p.txt
VELT_BUILD_CACHE=$d VELT_WHY_LIVE=1 VELT_SEMA_TIMINGS=1 timeout 60 /home/user/w/r/re/velt build --emit obj $p.velt -o /tmp/pp.o > $f 2>&1
echo "== $p $(grep 'bodies: std' $f | tail -1 | tr -s ' ')"; grep "error" $f | grep -v "^LIVE\|^ADT\|FIRST\|^MEMB" | head -3
n=$(grep -n "^FIRST any" $f | head -1 | cut -d: -f1); echo "any at ${n:-none}"; [ -n "$n" ] && { sed -n ${n}p $f | grep -oE "[a-z_]+\.rs:[0-9]+" | head -5 | tr '\n' ' '; echo; head -$n $f | grep "^LIVE ANY std\|^LIVE.*fn_props" | tail -8 | cut -c1-170; }
grep -n "^MEMBERS" $f | head -2 | cut -c1-500; done
