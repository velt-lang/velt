#!/bin/bash
# clock.sh <prog> <n> <tc>...: median ms of an edit's build, in turn
cd /home/user/w; export VELT_ZIG=$(cat zigpath) VELT_HOME=/home/user/w/fbd/home VELT_BUILD_STAMP=off; unset VELT_STD; p=$1; n=$2; shift 2
for t in "$@"; do b=$t/bin/veltc; [ -x $b ] || b=$t/bin/velt; mkdir -p ck-$t; cp fbd/hello/$p.velt ck-$t/p.velt; cp fbd/hello/a.txt ck-$t/ 2>/dev/null; (cd ck-$t; VELT_BUILD_CACHE=$PWD/c ../$b build p.velt -o a >/dev/null 2>&1; VELT_BUILD_CACHE=$PWD/c ../$b build p.velt -o a >/dev/null 2>&1; : > ms-$p); done
for i in $(seq $n); do for t in "$@"; do b=$t/bin/veltc; [ -x $b ] || b=$t/bin/velt; (cd ck-$t; echo "console.log(\"e$i$RANDOM\");" >> p.velt; a=$(date +%s%N); VELT_BUILD_CACHE=$PWD/c ../$b build p.velt -o a >/dev/null 2>&1; z=$(date +%s%N); echo $(((z-a)/100000)) >> ms-$p); done; done
for t in "$@"; do echo "$p $t $(sort -n ck-$t/ms-$p | awk '{a[NR]=$1/10} END {print "median " a[int((NR+1)/2)] " ms, best " a[1]}')"; done
