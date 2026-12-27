#!/bin/bash
# rel.sh <tree> <toolchain>: a release compiler of a tree, packed with its std
. /home/user/w/env.sh; export CARGO_TARGET_DIR=$W/targetp VELT_STD=$W/$1/std; cd $W/$1; find crates -name '*.rs' -print0 | xargs -0 touch
cargo build --release -p velt_support -p veltc --bins --lib > $W/run/rel-$1.log 2>&1 || { echo "release $1 FAILED" >> $W/run/b10l/steps; exit 1; }
T=$W/$2; mkdir -p $T/bin $T/lib; cp $CARGO_TARGET_DIR/release/velt $T/bin/veltc; cp $CARGO_TARGET_DIR/release/libvelt_support.a $T/lib/; cp -R std $T/std; find $T/std -name '*.test.velt' -type f -delete
unset VELT_STD; export VELT_BUILD_CACHE=off; cd $W
for k in hooks generator-host std-snapshot std-unit; do $T/bin/veltc cache $k --out $T/lib/$([ $k = generator-host ] && echo generate-host || echo $k) >> run/pack-$2.log 2>&1 || echo "pack $2 $k FAILED" >> run/b10l/steps; done
echo "release $1 packed $2 $(date -u +%H:%M:%SZ)" >> run/b10l/steps
