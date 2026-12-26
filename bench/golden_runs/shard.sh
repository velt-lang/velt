#!/bin/bash
# shard.sh <tree> <cfg> <i>
S=/PATH/TO/SCRATCH
. $S/env.sh; cfg $1 $2
R=$S/res/$1-$2-$3
export VELT_GOLDEN_SHARD=$3/32 VELT_GOLDEN_WORK=$C/work VELT_GOLDEN_REPORT=$R.known
cd $CARGO_MANIFEST_DIR
s=$(date +%s); $(cat $T/golden.bin) golden --exact --nocapture > $R.log 2>&1; rc=$?
grep -aoE '^(tests/golden|examples)/[^ :]*\.velt( \[[^]]*\]| passes)?:' $R.log | sort -u > $R.red
echo "$1 $2 $3/32 rc=$rc $(( $(date +%s)-s ))s red=$(wc -l < $R.red) $(grep -a '^golden: [0-9]* files' $R.log)" | tee -a $S/progress
