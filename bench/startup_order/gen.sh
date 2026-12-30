#!/usr/bin/env bash
# Regenerates crates/velt_link/startup_order/linux.txt: the functions a release program runs to
# start, to serve its first requests and to idle, in the order they first run. The release link
# on Linux puts them first in `.text` (velt_link startup_order.rs), so the few pages they need
# are next to each other, not one in each 64 KiB the kernel maps around a page fault.
#
# The program is the HTTP hello server (examples/http_hello.velt), traced by valgrind's lackey
# from start through two requests to idle. Linux x86_64, with valgrind, curl, nm, clang or gcc,
# and lld (`ld.lld`) installed.
#
# Usage: bench/startup_order/gen.sh <velt> [out]   (run from the repository root)
set -eu
velt=$(realpath "$1")
repo=$(pwd)
out=${2:-$repo/crates/velt_link/startup_order/linux.txt}
here=$repo/bench/startup_order
work=$(mktemp -d)
pid=
trap '[ -z "$pid" ] || kill -- -$pid 2>/dev/null || true; rm -rf "$work"' EXIT
port=$((20000 + RANDOM % 20000))
cat > "$work/package.velt" <<EOF
import type { Package } from "velt/package";

export const pkg: Package = {
  name: "startup-order",
  version: "0.1.0",
  dependencies: { "velt/net/http/server": { path: "$repo/packages/http-server" } },
};
EOF
sed "s/port: 8080/port: $port/" examples/http_hello.velt > "$work/main.velt"
(cd "$work" && VELT_LINKER=$here/keep_symbols.sh VELT_STD=${VELT_STD:-$repo/std} \
  "$velt" build --release main.velt -o hello)
VELT_THREADS=1 setsid valgrind --tool=lackey --trace-mem=yes --log-file="$work/lackey.log" \
  "$work/hello" > "$work/stdout" 2>&1 &
pid=$!
for _ in $(seq 120); do
  grep -q listening "$work/stdout" && break
  sleep 1
done
grep -q listening "$work/stdout" || { echo "the server did not start" >&2; exit 1; }
curl -sf "http://127.0.0.1:$port/" > /dev/null
curl -sf "http://127.0.0.1:$port/json" > /dev/null
# Idle long enough for the scheduler's and the reactor's idle paths (timers, parking).
sleep 5
kill -TERM -- -$pid
wait $pid 2>/dev/null || true
pid=
python3 -I "$here/order.py" "$work/hello" "$work/lackey.log" "$out"
