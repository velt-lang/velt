#!/bin/bash
# ct.sh <tree> <target dir> <label> <cargo args>...: cargo in r<tree>, result to steps
. /home/user/w/env.sh; t=$1; export CARGO_TARGET_DIR=$W/$2 VELT_STD=$W/r$t/std CARGO_BUILD_JOBS=4; l=$3; shift 3; cd $W/r$t
cargo "$@" > $W/run/ct-$l.log 2>&1; c=$?
echo "$(date -u +%H:%M:%SZ) review $l $c $(grep '^test result' $W/run/ct-$l.log | tail -1)" >> $W/run/b10l/steps
