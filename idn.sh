#!/bin/bash
# idn.sh: every golden with std up front and on demand, 40/40 downwards; a note per shard
. /home/user/w/env.sh; export CARGO_TARGET_DIR=$W/targeti VELT_STD=$W/idn/std CARGO_BUILD_JOBS=4 RUSTUP_TOOLCHAIN=1.99.0; cd $W/idn; mkdir -p $W/run/idn
cargo test -p veltc --test eager_std_identity --no-run > $W/run/idn/build.log 2>&1 || { echo "BUILD FAILED"; exit 1; }
E=$(grep -oE '/home[^)]*eager_std_identity-[0-9a-f]+' $W/run/idn/build.log | tail -1); cd crates/veltc
for i in $(seq 40 -1 1); do
  if crew show T-1153 2>/dev/null | grep -qE "identity $i/40:"; then echo "met at $i"; break; fi
  s=$(date +%s); VELT_VIR_IDENTITY=all VELT_GOLDEN_SHARD=$i/40 CARGO_MANIFEST_DIR=$PWD $E --ignored --nocapture > $W/run/idn/$i.log 2>&1; c=$?
  n=$(grep -oE 'shard [0-9]+/[0-9]+: [0-9]+ files' $W/run/idn/$i.log | grep -oE '[0-9]+ files'); d=$(grep -cE '^\s*(differs|DIFF)|differ:' $W/run/idn/$i.log)
  echo "$i exit $c $(( $(date +%s)-s ))s $n; lines with differ $d" | tee -a $W/run/idn/sum
  crew note T-1153 "identity $i/40: ${n:-no count printed}, exit $c, $(( $(date +%s)-s )) s" >/dev/null 2>&1
done; echo IDN END
