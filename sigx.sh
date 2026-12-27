#!/bin/bash
cd /home/user/w/rlv; export VELT_ZIG=$(cat /home/user/w/zigpath) GIT_LFS_SKIP_SMUDGE=1
for v in lvr:rlv mr:rk13; do bench/sigx_page/check.sh /home/user/w/r/${v%:*}/velt /home/user/w/${v#*:}/std /home/user/w/sigx > /home/user/w/run/sigx-${v%:*}.log 2>&1; echo "$(date -u +%H:%M:%SZ) review sigx ${v%:*} $? $(grep rounds= /home/user/w/run/sigx-${v%:*}.log | tr '\n' ';')" >> /home/user/w/run/b10l/steps; done
