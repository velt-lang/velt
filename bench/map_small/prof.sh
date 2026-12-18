#!/bin/bash
# base/head std, one release velt, `--release -g`; cachegrind per function of the regressing rows.
set -u
S=${WORK:-~/velt-build/small-maps}; W=${TREE:-$PWD}; V=$S/rel/release/velt; P=$S/prof; mkdir -p $P; L=$P/prof.log; : > $L
BASE=$S/stdbase/std; HEAD=$W/std
cd $W
for p in bench/json/edit.velt bench/map_null/live_nullable.velt bench/set_algebra.velt; do
  n=$(basename $p .velt)
  for side in base head; do
    std=$BASE; [ $side = head ] && std=$HEAD
    d=$(dirname $p); f=$d/$n.prof-$side.velt; cp $p $f; echo "// $side" >> $f
    (cd $d && VELT_STD=$std VELT_HOME=$S/rows/home-$side VELT_PREBUILT_HOOKS=0 timeout 1800 $V build --release -g $(basename $f) -o $P/$n.$side > $P/$n.$side.build 2>&1)
    rm -f $f
    (cd $d && setsid timeout 2400 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=$P/cg.$n.$side $P/$n.$side > /dev/null 2> $P/$n.$side.cg)
    echo "$n $side $(grep -E 'I *refs' $P/$n.$side.cg)" >> $L
    cg_annotate --auto=no $P/cg.$n.$side 2>/dev/null | head -60 > $P/top.$n.$side.txt
  done
done
echo PROF-END >> $L
