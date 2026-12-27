#!/bin/bash
# dbgi.sh <args>...: debug builds by instructions: the base std, the object, the engine from source
cd /home/user/w/rb; export VELT_ZIG=$(cat ../zigpath) VELT_HOME=/home/user/w/ab/home; export -n VELT_STD
VELT_BUILD_CACHE=$PWD/cd2-obj ../tcm/bin/veltc build short.velt -o Dobj >Dobj.err 2>&1 || head -3 Dobj.err
VELT_PREBUILT_HOOKS=0 VELT_BUILD_CACHE=$PWD/cd2-src ../tcm/bin/veltc build short.velt -o Dsrc >Dsrc.err 2>&1 || head -3 Dsrc.err
for a in "$@"; do for t in base obj src; do valgrind --tool=callgrind --callgrind-out-file=/dev/null ./D$t $a 2>&1 >D$t.$a | grep -oE "Collected : [0-9]+" | cut -d' ' -f3 > Di.$t.$a & done; wait
r=; z=$(cat Di.base.$a); for t in base obj src; do i=$(cat Di.$t.$a); r="$r $t $(awk "BEGIN{printf \"%.0fM %+.1f%%\",$i/1e6,($i/$z-1)*100}")"; done; cmp -s Dbase.$a Dobj.$a && cmp -s Dbase.$a Dsrc.$a || r="$r DIFFERENT"; echo "debug $a $r"; done
