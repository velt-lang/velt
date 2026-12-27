#!/bin/bash
# pre.sh <tree> <target dir> <label>: precheck, its own exit code to steps
. /home/user/w/env.sh; cd $W/$1; CARGO_TARGET_DIR=$W/$2 VELT_STD=$PWD/std cargo xtask precheck > $W/run/pre-$3.log 2>&1; c=$?
echo "$(date -u +%H:%M:%SZ) review precheck $3 $c $(grep -A9 'precheck FAILED' $W/run/pre-$3.log | tr '\n' ' ' | cut -c1-300)" >> $W/run/b10l/steps
