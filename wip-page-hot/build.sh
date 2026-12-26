#!/bin/bash
# build.sh <velt> <std> <work dir>: hot.tsx, --release with its symbols kept, a cache and home of its own.
# <velt> with its release runtime (libvelt_support.a) beside it. Needs 10 GB of memory for a while: one at a time.
set -u
here=$(cd "$(dirname "$0")" && pwd) repo=$(cd "$here/.." && pwd); velt=$(realpath "$1") std=$(realpath "$2"); mkdir -p "$3"; out=$(realpath "$3")
kit=$out/sigx
if [ ! -d "$kit/check" ]; then
  git clone -q https://github.com/signalxjs/core "$kit" && git -C "$kit" checkout -q 452906f || exit 2
  mkdir -p "$kit/node_modules/@sigx" "$kit/check"
  for p in "$kit"/packages/*; do ln -s "$p" "$kit/node_modules/@sigx/$(basename "$p")"; done
  cp "$repo/bench/sigx_page/package.velt" "$kit/"
fi
cp "$here/hot.tsx" "$repo/bench/http/workers/sigx/src/pages.tsx" "$kit/check/"
. "$repo/bench/pinned_zig.sh"
mkdir -p "$out/cache" "$out/home"; cd "$kit" || exit 2
VELT_LINKER=$repo/bench/sigx_counts/keepsyms.sh VELT_STD=$std VELT_HOME=$out/home VELT_BUILD_CACHE=$out/cache \
  VELT_PREBUILT_HOOKS=0 VELT_STD_OBJECT=0 "$velt" build --release check/hot.tsx -o "$out/hot" > "$out/log" 2>&1
echo "build exit $?"; size "$out/hot"
