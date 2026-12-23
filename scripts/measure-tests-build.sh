#!/usr/bin/env bash
# Builds the workspace's tests in one of three ways ($WHAT) and packs them for nextest; prints the
# seconds of each step and the archive's size.
set -euo pipefail
[ -z "${DEBUG:-}" ] || export CARGO_PROFILE_DEV_DEBUG="$DEBUG"
if [ -n "${LINKER:-}" ]; then
  export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER="$LINKER"
  PATH="$(cygpath -u "$(rustc --print sysroot)")/lib/rustlib/x86_64-pc-windows-msvc/bin:$PATH"
fi
step() {
  local name=$1 start=$SECONDS
  shift
  "$@"
  echo "MEASURE $name $((SECONDS - start)) s"
}
case "$WHAT" in
  one-call) build=(--lib --bins --tests) pack=() ;;
  unit) build=(--lib --bins) pack=(--lib --bins) ;;
  integration) build=(--lib --bins) pack=(--test '*') ;;
esac
if [ "$WHAT" = one-call ]; then
  step build cargo build --workspace --exclude xtask "${build[@]}" --timings
  step pack cargo nextest archive --workspace --archive-file tests.tar.zst
else
  # The libraries' own test builds start while the libraries still build.
  step build cargo nextest archive --workspace "${pack[@]}" --archive-file tests.tar.zst --timings
  step libraries cargo build --workspace --exclude xtask "${build[@]}"
fi
ls -l tests.tar.zst
