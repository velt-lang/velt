#!/bin/bash
# langcheck.sh <compiler>: every golden of tests/golden/lang through check: refused iff it has an .err
cd ${T:-/home/user/branches/errtests}/tests/golden/lang; export VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off
one() { f=$1; b=${f%.*}; o=$(VELT_HOME=/home/user/build/pe-home-$2 VELT_STD=/home/user/build/std-$2 timeout 120 /home/user/build/bin/$2/velt check $f 2>&1); rc=$?; want=0; [ -f $b.err ] && want=1; case "$o" in *ICE*|*panicked*) echo "ICE $f";; esac; [ $rc = $want ] && echo "ok $f" || echo "BAD $f rc=$rc want=$want $(echo "$o" | grep -m1 error | cut -c1-160)"; }
export -f one; git ls-files . | grep -E '\.velt$|\.ts$' | grep -vE '(^|/)_|/(pkg|packages|node_modules)/' | xargs -P 4 -I{} bash -c "one {} $1" | sort > /home/user/build/r10/lang-$1.txt; cut -d' ' -f1 /home/user/build/r10/lang-$1.txt | sort | uniq -c
