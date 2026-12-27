R=/home/user/r
export CARGO_TARGET_DIR=$R/target CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=line-tables-only VELT_STD=$R/tip/std VELT_HOME=$R/home TMPDIR=$R/tmp
export VELT_ZIG=/home/user/r/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig
export PATH=/home/user/r/wt/wasmtime-v49.0.1-x86_64-linux:$PATH
export PATH=/home/user/r/nx:$PATH
export P_plain=/home/user/r/s/plain.velt P_size=/home/user/r/s/size.velt P_hello=/home/user/b9/examples/http_hello.velt P_chat=$(ls /home/user/b9/examples/apps/chat/src/main.velt 2>/dev/null || ls /home/user/b9/examples/apps/chat/src/*.velt | head -1)
