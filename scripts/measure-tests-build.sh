#!/usr/bin/env bash
# Builds the workspace's libraries and programs, then every test executable, and packs them for
# nextest; prints the seconds of each step and the sizes.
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
step libs-and-bins cargo build --workspace --exclude xtask --lib --bins --timings
sccache --show-stats || true
step test-executables cargo test --workspace --no-run --timings
sccache --show-stats || true
step wasm-runtimes cargo build -p velt_support --target wasm32-wasip1 --target wasm32-unknown-unknown
cat >> .config/nextest.toml <<'T'

[profile.default.archive]
include = [
  { path = "debug/libvelt_support.a", relative-to = "target", on-missing = "ignore" },
  { path = "debug/velt_support.lib", relative-to = "target", on-missing = "ignore" },
  { path = "debug/velt-kit", relative-to = "target", on-missing = "ignore" },
  { path = "debug/velt-kit.exe", relative-to = "target", on-missing = "ignore" },
  { path = "wasm32-wasip1/debug/libvelt_support.a", relative-to = "target", on-missing = "ignore" },
  { path = "wasm32-unknown-unknown/debug/libvelt_support.a", relative-to = "target", on-missing = "ignore" },
]
T
step archive cargo nextest archive --workspace --archive-file tests.tar.zst
ls -l tests.tar.zst
du -sh target target/debug/deps
echo "MEASURE largest"
ls -lS target/debug/deps | head -8
