until grep -q "^crates exit" /tmp/claude-0/-home-user-velt/caa279d5-2b38-5563-9a66-a690a9b26c44/tasks/bfterpmvl.output; do sleep 10; done
cd /home/user/branches/upay
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=false CARGO_TARGET_DIR=/home/user/w/target-base VELT_ZIG=$(cat /home/user/w/logs/zig.path) RUSTUP_TOOLCHAIN=1.99.0-x86_64-unknown-linux-gnu PATH=/home/user/w/wt:$PATH
cargo test --workspace -j 3 --test reload > /home/user/w/logs/jn.reload 2>&1; echo "reload exit $?"; grep -E "^test |FAILED|panicked|^error" /home/user/w/logs/jn.reload | head -20
cp tests/reload/closure_removed_whole/2/expect /dev/null; cargo test --workspace -j 3 --test function_counts > /home/user/w/logs/jn.fc 2>&1; echo "function_counts exit $?"; grep -E "^test |^error|statements|panicked" /home/user/w/logs/jn.fc | head -20
