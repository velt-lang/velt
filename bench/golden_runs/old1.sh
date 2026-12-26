#!/bin/bash
# old1.sh <golden path>: the golden as it was on 71a638b025, on the new compiler: refused, same, or what differs
S=/PATH/TO/SCRATCH
. $S/env.sh; GEN=-old cfg r4e default; export VELT_STD=/home/user/branches/r4e/std; ulimit -c 0
g=$1; n=$(echo ${g#tests/golden/} | tr / _); n=${n%.velt}; b=/home/user/branches/r4g/${g%.velt}; d=$S/oldrun/$n; mkdir -p $d; cd $d
timeout 100 $T/target/debug/velt build $b.velt -o $d/p > $d/build 2>&1; r=$?
exp=run; [ -f $b.err ] && exp=error
if [ $r != 0 ]; then e=$(grep -aoE '(error|ICE): .*' $d/build | head -1 | cut -c1-150); if [ $exp = error ]; then echo "ERRGOLD still refused | $n | $e"; else echo "REFUSED | $n | $e"; fi; exit; fi
timeout 30 $d/p > $d/out 2> $d/errs < /dev/null; rc=$?
if [ $exp = error ]; then echo "ERRGOLD builds, exit $rc | $n | $(head -1 $d/errs | cut -c1-100)"; exit; fi
want=0; [ -f $b.code ] && want=$(tr -dc 0-9 < $b.code)
if [ $rc = $want ] && { [ ! -f $b.out ] || cmp -s $b.out $d/out; }; then echo "SAME | $n |"; else echo "DIFFERS exit $rc (want $want) | $n | $(diff $b.out $d/out 2>/dev/null | grep '^[<>]' | head -2 | tr '\n' ' ' | cut -c1-120) $(head -1 $d/errs | cut -c1-110)"; fi
