#!/usr/bin/env bash
# build.sh <velt> <std> <out dir>: hot.tsx --release, with a cache and a home of its own.
# <velt>: a release velt (no debug assertions: with them std keeps its allocation checks) with
# libvelt_support.a of its commit beside it. Clones sigx (452906f) into ./kit once. KEEP=1 keeps the symbols.
set -eu
here=$(cd "$(dirname "$0")" && pwd); velt=$(cd "$(dirname "$1")" && pwd)/$(basename "$1"); std=$(cd "$2" && pwd); mkdir -p "$3"; out=$(cd "$3" && pwd)
kit=$here/kit
if [ ! -d "$kit/check" ]; then
  git clone -q https://github.com/signalxjs/core "$kit"; git -C "$kit" checkout -q 452906f
  mkdir -p "$kit/node_modules/@sigx" "$kit/check"
  for p in "$kit"/packages/*; do ln -s "$p" "$kit/node_modules/@sigx/$(basename "$p")"; done
  cp "$here/package.velt" "$kit/"
fi
cp "$here"/{hot,pages}.tsx "$kit/check/"
[ -z "${KEEP:-}" ] || export VELT_LINKER=$here/keepsyms.sh
cd "$kit"
VELT_STD=$std VELT_HOME=$out/home VELT_BUILD_CACHE=$out/cache VELT_PREBUILT_HOOKS=0 VELT_STD_OBJECT=0 "$velt" build --release check/hot.tsx -o "$out/hot"
