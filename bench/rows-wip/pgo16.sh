# batch 16's head: a plain full release build (timed), instrumented, trained with set 2, guided; nothing else beside. Each build in an empty directory
. /home/user/b9/env.sh; cd $D; T=x86_64-unknown-linux-gnu; S=51e2ebe3dc; N=2; W=tb16; export TREE=$W
build() { cd $D/$W; export CARGO_TARGET_DIR=$D/pgo16/$1 CARGO_BUILD_JOBS=4 CARGO_INCREMENTAL=0; s=$(date +%s); RUSTFLAGS="$2" cargo build --release --target $T -p veltc --bin velt > $D/pgo16/$1.log 2>&1; echo "$1 rc=$? $(( $(date +%s)-s )) s"; cd $D; }
lay() { python3 layout2.py $1 $2 $W && sed -i -E "s/0\.6\.0\+[0-9a-f]+/0.6.0+$S/" pk/$1/lib/targets/$T/kit.stamp && python3 st.py $1 $D/$W; }
R=$D/pgo16/raw$N; mkdir -p $R $D/pgo16/bin
build plain ""; ls -la pgo16/plain/$T/release/velt; cmp pgo16/plain/$T/release/velt rb16/velt && echo "plain is the compiler of the rows"
build gen "-Cprofile-generate=$D/pgo16/raw"; cp pgo16/gen/$T/release/velt rb16/libvelt_support.a pgo16/bin/
export LLVM_PROFILE_FILE=$R/%8m.profraw; s=$(date +%s); lay gen16 pgo16/bin; python3 train.py $D/pk/gen16/bin/velt $D/pgo16/home$N $N; echo "training $(( $(date +%s)-s )) s"; unset LLVM_PROFILE_FILE
P=$(cd $W; rustc --print sysroot)/lib/rustlib/$T/bin/llvm-profdata; $P merge -o $D/pgo16/set$N.profdata $R/*.profraw; echo "merge rc=$?"; $P show $D/pgo16/set$N.profdata | tail -5
build use$N "-Cprofile-use=$D/pgo16/set$N.profdata"; grep "^warning" pgo16/use$N.log | sort | uniq -c | head -5
mkdir -p rpgo16; cp pgo16/use$N/$T/release/velt rb16/libvelt_support.a rpgo16/; lay b16pgo rpgo16; df -h / | tail -1; echo pgo16end
