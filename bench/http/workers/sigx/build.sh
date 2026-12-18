#!/usr/bin/env bash
# usage: bench/http/workers/sigx/build.sh <velt> <std> <out dir>
# Builds everything run.sh serves (`npm ci` first):
# - <out>/velt-provider: velt/_server.velt's accept loop rendering src/'s pages with the sigx
#   provider written in Velt (provider/, examples/apps/sigx-ssr), the stand-in while sigx 1.0.2
#   itself doesn't build on Velt (#5212, #5231). Its HTML is byte-identical to Node's.
# - <out>/velt-provider-serve: the same render behind http-server's `serve` (velt/_serve.velt),
#   one process on VELT_THREADS workers: what Velt does today (built against <std> itself).
# - <out>/velt-sigx: the same server on sigx 1.0.2 from node_modules, only with BUILD_SIGX=1 (it
#   needs a compiler with #5212 and #5231 fixed: README.md names one; the log is <out>/velt-sigx.log).
# - dist/render.mjs for Node and Bun (node/build.mjs).
# Both Velt servers are built against a copy of <std> whose listen() also sets SO_REUSEPORT
# (velt/net has no option for it yet, #5224 P4), so N processes share one port. The copy differs
# from <std> by that one line.
set -euo pipefail
# The arguments may be relative to where the script was started: made absolute before the
# builds below change directory.
mkdir -p "$3"
velt=$(realpath "$1") std=$(realpath "$2") out=$(realpath "$3")
here=$(cd "$(dirname "$0")" && pwd)
rm -rf "$out/std"
cp -r "$std" "$out/std"
sock="$out/std/net/fd_socket.velt"
grep -q 'setOn(fd, sys.SOL_SOCKET, sys.SO_REUSEADDR);' "$sock"
# SO_REUSEPORT is 15 on Linux.
sed -i 's/^\( *\)setOn(fd, sys.SOL_SOCKET, sys.SO_REUSEADDR);/&\n\1setOn(fd, sys.SOL_SOCKET, 15);/' "$sock"
grep -q 'setOn(fd, sys.SOL_SOCKET, 15);' "$sock"

# The provider package resolves sigx's module names through its own aliases, which apply only
# to files inside it: it builds copies of the pages.
mkdir -p "$here/provider/src"
cp "$here/src/pages.tsx" "$here/src/render.tsx" "$here/provider/src/"
sed 's#"../src/render"#"./src/render"#' "$here/velt/_server.velt" > "$here/provider/_server.velt"
sed 's#"../src/render"#"./src/render"#' "$here/velt/_serve.velt" > "$here/provider/_serve.velt"
(cd "$here/provider" && VELT_STD="$out/std" "$velt" build --release _server.velt -o "$out/velt-provider")
# "Velt today": the provider's render behind http-server's `serve` on VELT_THREADS workers.
(cd "$here/provider" && VELT_STD="$std" "$velt" build --release _serve.velt -o "$out/velt-provider-serve") \
  > "$out/velt-provider-serve.log" 2>&1 \
  || echo "velt-provider-serve: build failed, see $out/velt-provider-serve.log"
if [[ ${BUILD_SIGX:-0} == 1 ]]; then
  (cd "$here" && VELT_STD="$out/std" "$velt" build --release velt/_server.velt -o "$out/velt-sigx") \
    > "$out/velt-sigx.log" 2>&1 || echo "velt-sigx: build failed, see $out/velt-sigx.log"
fi
(cd "$here" && node node/build.mjs)
echo "built in $out"
