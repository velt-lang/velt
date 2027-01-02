#!/bin/bash
# chk.sh <file>: velt check with base and head; prints the file when they differ
f=$1; W=/home/user/w; B=${BASE_T:-$W/target}; 
a=$(cd $W/sort && VELT_HOME=$W/vh VELT_STD=$W/sort/std VELT_BUILD_CACHE=off timeout 60 $B/debug/velt check "$f" 2>&1; echo $?)
b=$(cd $W/sort && VELT_HOME=$W/vh2 VELT_STD=${ST:-$W/all/std} VELT_BUILD_CACHE=off timeout 60 ${TG:-$W/target2}/debug/velt check "$f" 2>&1; echo $?)
[ "${a//$W\/sort\//}" = "$(echo "$b" | sed "s#${H:-$W/all}/##g")" ] || { echo "DIFF $f"; diff <(echo "$a") <(echo "$b") | head -6; }
