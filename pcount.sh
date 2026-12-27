#!/bin/bash
# pcount.sh <toolchain>... : std bodies checked and sema's ms, whole and by the unit, per small program
cd /home/user/w/fbd/hello; export VELT_ZIG=$(cat /home/user/w/zigpath) VELT_HOME=/home/user/w/fbd/home VELT_BUILD_STAMP=off; unset VELT_STD
for p in ${P:-a map set rec wf re rel json fsr}; do for t in $T; do for u in ""; do d=$(mktemp -d /tmp/cc.XXXX)
e=$(VELT_UNITS=$u VELT_BUILD_CACHE=$d VELT_SEMA_TIMINGS=1 /home/user/w/$t/bin/veltc build --timings $p.velt -o /tmp/pc.o 2>&1)
echo "$p $t units=${u:-off} $(echo "$e" | grep 'bodies: std' | tail -1 | tr -s ' ' | cut -d' ' -f4-) sema $(echo "$e" | grep -oE '^velt: sema +[0-9.]+' | tail -1 | tr -s ' ' | cut -d' ' -f3)"; done; done; done
