#!/bin/bash
# list.sh <tree> <cfg> <listfile> <name>: the goldens of a list
S=/PATH/TO/SCRATCH
. $S/env.sh; cfg $1 $2; R=$S/res/$1-$2-$4
export VELT_GOLDEN_FILE=$3 VELT_GOLDEN_WORK=$C/work-$4
cd $CARGO_MANIFEST_DIR; $(cat $T/golden.bin) golden --exact --nocapture > $R.log 2>&1
echo "$1 $2 $4: $(grep -a '^golden: [0-9]* files' $R.log)"; python3 -I $S/cluster.py $R.log
