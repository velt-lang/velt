set -e
cd /root/velt-branches/b54
bash scripts/fetch-zig.sh /root/r/zig > /root/r/logs/zigpath
export VELT_ZIG=$(tail -1 /root/r/logs/zigpath) CARGO_TARGET_DIR=/root/r/target GITHUB_REF_TYPE=tag GITHUB_REF_NAME=v0.7.0
rustup target add wasm32-unknown-unknown wasm32-wasip1
sh scripts/package.sh --no-musl --no-archive --lld /root/r/side/velt-0.6.0-x86_64-unknown-linux-gnu/lib/velt/lld
