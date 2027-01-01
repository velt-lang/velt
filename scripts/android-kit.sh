#!/usr/bin/env bash
# Makes what `velt build --target <arch>-linux-android` needs in a checkout: the runtime library for the
# target and its link kit (docs/internals/linking.md "Android"), in target/lib/targets/<triple>.
#
#   scripts/android-kit.sh <x86_64|aarch64> [debug|release]
#
# The runtime's C sources need Android's headers: those of the NDK in $ANDROID_NDK_HOME, or, without
# one, of a checkout of android.googlesource.com/platform/bionic in $BIONIC (then `clang` on PATH
# compiles). `debug` is the runtime velt itself links in a debug build of the compiler.
set -euo pipefail
cd "$(dirname "$0")/.."
arch=${1:?usage: scripts/android-kit.sh <x86_64|aarch64> [debug|release]}
profile=${2:-debug}
triple=$arch-linux-android
name=${triple//-/_}
level=29
target=${CARGO_TARGET_DIR:-target}

cc=clang
if [ -n "${ANDROID_NDK_HOME:-}" ]; then
  bin=$(echo "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin)
  export "CC_$name=$bin/$triple$level-clang" "CXX_$name=$bin/$triple$level-clang++"
  export "AR_$name=$bin/llvm-ar"
  cc=$bin/clang
elif [ -n "${BIONIC:-}" ]; then
  case $arch in
    x86_64) kernel=x86 ;;
    aarch64) kernel=arm64 ;;
  esac
  libc=$BIONIC/libc
  flags="--target=$triple$level -nostdinc -isystem $(clang -print-resource-dir)/include"
  for dir in include "kernel/uapi/asm-$kernel" kernel/uapi kernel/android/uapi; do
    flags="$flags -isystem $libc/$dir"
  done
  export "CC_$name=clang" "CXX_$name=clang++" "AR_$name=ar"
  export "CFLAGS_$name=$flags" "CXXFLAGS_$name=$flags"
else
  echo "set ANDROID_NDK_HOME (an NDK) or BIONIC (a checkout of bionic)" >&2
  exit 1
fi

rustup target add "$triple"
[ -d "$(rustc --print sysroot)/lib/rustlib/src/rust/src/llvm-project/libunwind" ] \
  || rustup component add rust-src
options=()
[ "$profile" = release ] && options=(--release)
cargo build -p velt_support --target "$triple" ${options[@]+"${options[@]}"}
cargo run -p velt_link --bin velt-kit -- build --target "$triple" \
  --cc "$cc" --out "$target/lib/targets/$triple" \
  --runtime "$target/$triple/$profile/libvelt_support.a"
