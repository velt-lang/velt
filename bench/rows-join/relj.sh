D=/home/user/b9; cd $D/tip; export CARGO_BUILD_JOBS=4 CARGO_TARGET_DIR=$D/relct CARGO_INCREMENTAL=0 RUSTC_WRAPPER=
date -u; cargo build --release -p veltc --bin velt > $D/rel-j.log 2>&1 && cargo build --release -p velt_support >> $D/rel-j.log 2>&1 && mkdir -p $D/rj && cp $D/relct/release/velt $D/relct/release/libvelt_support* $D/rj/ && $D/rj/velt --version || { echo FAILED; tail -30 $D/rel-j.log; exit 1; }
date -u; echo BUILT
