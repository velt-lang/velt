#!/bin/bash
# lcount.sh: functions a first build compiles itself, empty cache, whole and VELT_UNITS=auto
cd /home/user/w/fbd/hello; export VELT_ZIG=$(cat /home/user/w/zigpath) VELT_HOME=/home/user/w/fbd/home VELT_BUILD_STAMP=off; unset VELT_STD
for p in $P; do for t in $T; do for u in off auto; do d=$(mktemp -d /tmp/cc.XXXX)
e=$(VELT_UNITS=$u VELT_BUILD_CACHE=$d VELT_SEMA_TIMINGS=1 /home/user/w/$t/bin/veltc build --timings $p.velt -o /tmp/pc.o 2>&1)
echo "$p $t $u $(echo "$e" | grep -oE '[0-9]+ of [0-9]+ functions' | head -1), std bodies $(echo "$e" | grep 'bodies: std' | tail -1 | grep -oE 'x[0-9]+')"; done; done; done
