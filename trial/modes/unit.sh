#!/bin/bash
# unit.sh <out dir>: as all.sh, std's part from its unit, kept on disk
out=$1; mkdir -p $out; cd /home/user/wci
export VELT_BUILD_CACHE=off VELT_UNITS=always VELT_UNITS_DISK=/home/user/rows/nt/units HOME=/home/user/rows/nt/hu VELT_HOME=/home/user/rows/nt/hu/velt
one() { f=$1; k=$(echo $f | tr '/ ' '__'); VELT_NOTES=$2/$k.n timeout 120 target/debug/velt-nt check $f > $2/$k.log 2>&1; echo "$? $f" >> $2/codes.txt; }
export -f one
one tests/golden/m2/classes.velt $out
find tests/golden -name '*.velt' | sort | head -${2:-100000} | xargs -P 4 -I{} bash -c 'one {} '$out
