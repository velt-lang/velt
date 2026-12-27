W=/home/user/w; L=$W/logs; cd /home/user/branches/upay; S=crates/velt_vir/src/lower/can_throw/solve.rs
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=false CARGO_TARGET_DIR=$W/target-base VELT_ZIG=$(cat $L/zig.path) RUSTUP_TOOLCHAIN=1.99.0-x86_64-unknown-linux-gnu PATH=$W/wt:$PATH
t(){ cargo test -j 4 -p velt_vir --lib view_reads 2>&1 | grep -E "^test |^error"; }
git checkout -q -- $S
if ! grep -q "red control done" $L/vr.res 2>/dev/null; then
sed -i 's/if let Some(xs) = self.viewed_by(f) {/if let Some(xs) = self.viewed_by(f).filter(|_| false) {/' $S; git diff --stat | head -2; echo "-- without the block"; t; git checkout -q -- $S; touch $S; echo "-- with it"; t; echo "red control done" >> $L/vr.res; fi
git status --short | head -2
cargo test -j 4 --workspace --no-run --test golden > $L/vr.build 2>&1; echo "golden build $?"
export VELT_CAN_THROW=strict
for m in debug release; do for g in view proxy frozen; do grep -q "^$m $g 0" $L/vr.res && continue; VELT_GOLDEN_MODES=$m VELT_GOLDEN_LLVM=all VELT_GOLDEN=$g cargo test --workspace --test golden -- --nocapture > $L/vr.$m.$g 2>&1; e=$?; echo "$m $g $e" | tee -a $L/vr.res; grep -E "^test .*FAILED|FAIL |mismatch|files? red" $L/vr.$m.$g | head; date -u +%T; done; done
