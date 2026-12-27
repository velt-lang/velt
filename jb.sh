#!/bin/bash
# jb.sh <tree> <target>: a debug-profile compiler of the tree with its runtime and std beside it in t-<tree>
. /home/user/w/env.sh; export CARGO_TARGET_DIR=$W/$2 VELT_STD=$W/$1/std CARGO_BUILD_JOBS=4; cd $W/$1; find crates -name '*.rs' -print0 | xargs -0 touch
cargo build -p veltc --bin velt > $W/run/jb-$1.log 2>&1 && cargo build -p velt_support >> $W/run/jb-$1.log 2>&1 || { echo "$1 FAILED"; exit 1; }
mkdir -p $W/t-$1; cp $CARGO_TARGET_DIR/debug/velt $CARGO_TARGET_DIR/debug/libvelt_support* $W/t-$1/; echo "$1 built $(date -u +%T)"
