cd /home/user/branches/r7748; git ls-files 'crates/**/*.rs' | xargs touch -c
export CARGO_TARGET_DIR=/home/user/w/t48 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_DEV_STRIP=symbols VELT_ZIG=/home/user/w/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig
cargo check -p velt_sema 2>&1 | grep -E '^error|^  -->' -A6 | head -40
cargo build --workspace --bin velt > /tmp/bt.log 2>&1; echo "rc=$?"; tail -2 /tmp/bt.log
