#!/bin/bash
# nv.sh <tree> <debug|release> <probe>...: each probe's stdout and exit code
S=/PATH/TO/SCRATCH
. $S/env.sh; t=$1 m=$2; shift 2; GEN=-nv$m cfg $t default; export VELT_STD=/home/user/branches/$t/std; ulimit -c 0; d=$S/nv/$t-$m; mkdir -p $d; cd $d
f=; [ $m = release ] && f=--release
for p in "$@"; do cp ../$p.velt .; timeout 100 $T/target/debug/velt build $f $p.velt -o $p.bin > $p.b 2>&1 && { timeout 20 ./$p.bin > $p.out 2>&1; echo "rc $?" >> $p.out; } || { echo "BUILD: $(grep -aoE '(error|ICE).*' $p.b | head -2 | tr '\n' ' ' | cut -c1-240)" > $p.out; }; done
