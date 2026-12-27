#!/bin/bash
# run.sh <label> <compiler> <std> <dir> [args...] (env passes): builds and compares every program with Node
L=$1; V=$2; S=$3; D=$4; shift 4; W=/home/user/w; export VELT_ZIG=$(cat $W/zigpath) VELT_HOME=$W/wr/home VELT_BUILD_CACHE=$W/wr/c-$L L V D; [ "$S" = - ] && unset VELT_STD || export VELT_STD=$S
export VELT_BUILD_STAMP=off; mkdir -p $W/wr/x-$L; : > $W/wr/$L.res; export ARGS="$*"
one() { p=$1; x=/home/user/w/wr/x-$L/$p; if ! timeout 60 $V build $ARGS $D/$p.velt -o $x > $x.log 2>&1; then echo "$p NOBUILD $(grep -m1 error: $x.log | cut -c1-150)"; else timeout 10 $x > $x.out 2>&1; c=$?; if ! cmp -s $x.out $D/$p.node; then echo "$p DIFF exit $c"; fi; fi >> /home/user/w/wr/$L.res; [ -z "$KEEPX" ] && : > $x; }
export -f one
ls $D/*.velt | xargs -n1 basename | sed 's/\.velt//' | xargs -P${P:-3} -I{} bash -c 'one {}'
echo "$L: $(grep -c DIFF $W/wr/$L.res) differ, $(grep -c NOBUILD $W/wr/$L.res) not built of $(ls $D/*.velt | wc -l)"
