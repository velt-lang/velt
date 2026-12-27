. /home/user/b9/env.sh; cd $D/tb15; export CARGO_TARGET_DIR=$D/pgo/gen CARGO_BUILD_JOBS=4 CARGO_INCREMENTAL=0; T=x86_64-unknown-linux-gnu
s=$(date +%s); RUSTFLAGS="-Cprofile-generate=$D/pgo/raw" cargo build --release --target $T -p veltc --bin velt > $D/pgo/gen.log 2>&1; echo "instrumented rc=$? $(( $(date +%s)-s )) s"
s=$(date +%s); cargo build --release --target $T -p velt_support >> $D/pgo/gen.log 2>&1; echo "support rc=$? $(( $(date +%s)-s )) s"; ls -la $D/pgo/gen/$T/release/velt; echo pgo1end
