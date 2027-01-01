#!/bin/bash
# Builds the compiler of one ref for measuring, and lays it out under /home/user/m/<name>:
#   build_ref.sh <name> <git ref>
# A worktree /home/user/branches/m-<name>, a build directory /home/user/build/m (one for all refs, used
# by one build at a time), the compiler built with optimizations and without debug assertions, and the
# release runtime library beside it.
set -euo pipefail
name=$1
ref=$2
main=/home/user/velt
tree=/home/user/branches/m-$name
out=/home/user/m/$name
if [ ! -d "$tree" ]; then
  git -C "$main" worktree add --detach "$tree" "$ref" > /dev/null
fi
cd "$tree"
git ls-files 'crates/**/*.rs' | xargs touch
export CARGO_TARGET_DIR=/home/user/build/m
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0
export CARGO_PROFILE_DEV_OPT_LEVEL=2
export CARGO_PROFILE_DEV_DEBUG_ASSERTIONS=false
cargo build -p veltc --bin velt
cargo build --release -p velt_support
mkdir -p "$out"
cp "$CARGO_TARGET_DIR/debug/velt" "$out/velt"
cp "$CARGO_TARGET_DIR/release/libvelt_support.a" "$out/libvelt_support.a"
git rev-parse HEAD > "$out/ref"
echo "$tree" > "$out/tree"
echo "built $name at $(cat "$out/ref")"
