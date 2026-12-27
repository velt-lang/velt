# waits for the instrumented compiler, trains it (set $1), merges, builds guided, lays out as pk/b15pgo$1
. /home/user/b9/env.sh; D=/home/user/b9; cd $D; N=$1; T=x86_64-unknown-linux-gnu
until grep -q pgo1end pgo1.out; do sleep 5; done
until grep -qE FINISHED rel14.out || test $(grep -c error: rel14.out) -gt 1; do sleep 5; done
R=$D/pgo/raw$N; mkdir -p $R $D/pgo/bin; cp pgo/gen/$T/release/velt pgo/gen/$T/release/libvelt_support* pgo/bin/
export LLVM_PROFILE_FILE=$R/%8m.profraw
s=$(date +%s)
lay() { python3 layout2.py $1 $2 tb15 && sed -i -E "s/0\.6\.0\+[0-9a-f]+/0.6.0+1c0a4aee4c/" pk/$1/lib/targets/$T/kit.stamp && python3 st.py $1 $D/tb15; }
test -d pk/gen || lay gen pgo/bin
python3 train.py $D/pk/gen/bin/velt $D/pgo/home$N $N; echo "training $(( $(date +%s)-s )) s"; ls -la $R | head; git -C tb15 status --short | head
unset LLVM_PROFILE_FILE
P=$(cd tb15; rustc --print sysroot)/lib/rustlib/$T/bin/llvm-profdata; $P merge -o $D/pgo/set$N.profdata $R/*.profraw; echo "merge rc=$?"; $P show $D/pgo/set$N.profdata | tail -8
cd tb15; export CARGO_TARGET_DIR=$D/pgo/use$N CARGO_BUILD_JOBS=4 CARGO_INCREMENTAL=0; s=$(date +%s)
RUSTFLAGS="-Cprofile-use=$D/pgo/set$N.profdata" cargo build --release --target $T -p veltc --bin velt > $D/pgo/use$N.log 2>&1; echo "guided rc=$? $(( $(date +%s)-s )) s"; grep -c "^warning" $D/pgo/use$N.log; ls -la $CARGO_TARGET_DIR/$T/release/velt
cd $D; mkdir -p rpgo$N; cp pgo/use$N/$T/release/velt rb15f/libvelt_support* rpgo$N/; lay b15pgo$N rpgo$N; echo pgo2end
