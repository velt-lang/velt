#!/bin/bash
# all.sh <out dir> : every golden through `velt check` with the comparison
out=$1; mkdir -p $out; cd /home/user/wci
export VELT_BUILD_CACHE=off
one() { f=$1;  k=$(echo $f | tr '/ ' '__'); VELT_NOTES=$2/$k.n timeout 120 target/debug/velt-nt check $f > $2/$k.log 2>&1; echo "$? $f" >> $2/codes.txt; }
export -f one
find tests/golden -name '*.velt' | sort | xargs -P 4 -I{} bash -c 'one {} '$out
cat $out/*.n > $out.txt; rm -f $out/*.n
