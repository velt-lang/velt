D=@WORK@; cd $D/tip && git checkout -q -f --detach $1; export CARGO_BUILD_JOBS=4 CARGO_TARGET_DIR=$D/relct CARGO_INCREMENTAL=0 RUSTC_WRAPPER=
git ls-files 'crates/**/*.rs' | xargs touch; cargo clean --release -p velt_common -p velt_sema -p velt_vir -p veltc 2>/dev/null
cargo build --release -p veltc --bin velt > $D/rel-rf.log 2>&1 && mkdir -p $D/r-rf2 && cp $D/relct/release/velt $D/r-rf2/ && $D/r-rf2/velt --version && $D/r-rf2/velt --version | grep -q "$(git log -1 --format=%h | cut -c1-8)" && echo BUILT || { echo FAILED; tail -30 $D/rel-rf.log; }
