#!/bin/bash
. /home/user/w/env.sh; export CARGO_TARGET_DIR=$W/targetp VELT_STD=$W/rwh/std; mkdir -p $W/r/tr; cd $W/rwh; find crates -name '*.rs' -print0 | xargs -0 touch
cargo build --release -p velt_support -p veltc --bins --lib > $W/run/reltr.log 2>&1; c=$?
[ $c = 0 ] && cp $CARGO_TARGET_DIR/release/velt $CARGO_TARGET_DIR/release/libvelt_support* $W/r/tr/
echo "$(date -u +%H:%M:%SZ) review release tr $c" >> $W/run/b10l/steps
