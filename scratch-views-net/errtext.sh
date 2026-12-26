#!/bin/bash
# errtext.sh <compiler> <cmd check|build> <list>: is each line of the .err in what the compiler says (file name without its folder)
export C=$1 CMD=$2; cd ${T:-/home/user/branches/errtests}/tests/golden/lang; export VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off
one() { f=$1; d=$(dirname $f); b=$(basename $f); n=${b%.*}; cd $d; x=(); [ $CMD = build ] && x=(-o /home/user/build/r10/fx/bin-$$); o=$(VELT_HOME=/home/user/build/pe-home-$C VELT_STD=/home/user/build/std-$C timeout 120 /home/user/build/bin/$C/velt $CMD $b "${x[@]}" 2>&1); rc=$?; miss=0; first=; while IFS= read -r l; do [ -z "$l" ] && continue; case "$o" in *"$l"*) ;; *) miss=$((miss+1)); [ -z "$first" ] && first=$l;; esac; done < $n.err; [ $miss = 0 ] && [ $rc != 0 ] && echo "ok $f" || echo "BAD $f rc=$rc missing $miss: ${first:0:150}"; }
export -f one; xargs -P 4 -I{} bash -c 'one {}' < $3 | sort
