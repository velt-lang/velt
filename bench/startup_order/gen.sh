#!/usr/bin/env bash
# Regenerates crates/velt_link/startup_order/linux.txt: the functions a release program runs to
# start, to serve its first requests and to idle, in the order they first run. The release link
# on Linux puts them first in `.text` (velt_link startup_order.rs), so the few pages they need
# are next to each other, not one in each 64 KiB the kernel maps around a page fault.
#
# The programs are two HTTP servers, the hello one (examples/http_hello.velt) and an ordinary
# application (app.velt), traced by valgrind's lackey from start through a few requests, alone and
# on many connections at once, to idle. A function that runs and is not listed costs more than its
# size: the kernel maps the 64 KiB around it. Linux x86_64, with valgrind, curl, nm, clang or gcc,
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
cat > "$work/package.velt" <<EOF
import type { Package } from "velt/package";

export const pkg: Package = {
  name: "startup-order",
  version: "0.1.0",
  dependencies: { "velt/net/http/server": { path: "$repo/packages/http-server" } },
};
EOF
# Builds <source> as <name>, asks it for each <path> and traces it, <runs> times: which ways its workers
# take depends on how they meet, so one run lacks some.
traces=()
trace() {
  local name=$1 source=$2 runs=$3 run
  shift 3
  for run in $(seq "$runs"); do
    trace_once "$name" "$source" "$run" "$@"
    traces+=("$work/$name$run" "$work/$name$run.log")
  done
}
trace_once() {
  local name=$1$3 source=$2
  shift 3
  port=$((20000 + RANDOM % 20000))
  sed "s/port: 8080/port: $port/" "$source" > "$work/$name.velt"
  (cd "$work" && VELT_LINKER=$here/keep_symbols.sh VELT_STD=${VELT_STD:-$repo/std} \
    "$velt" build --release "$name.velt" -o "$name")
  VELT_THREADS=4 setsid valgrind --fair-sched=yes --tool=lackey --trace-mem=yes --log-file="$work/$name.log" \
    "$work/$name" "$port" > "$work/stdout" 2>&1 &
  pid=$!
  for _ in $(seq 120); do
    grep -q listening "$work/stdout" && break
    sleep 1
  done
  grep -q listening "$work/stdout" || { echo "$source did not start" >&2; exit 1; }
  local at=http://127.0.0.1:$port path
  for path in "$@"; do
    curl -sf "$at$path" > /dev/null
  done
  # Bodies, and a path it does not have.
  for path in /todos /todos /other; do
    curl -s -H 'content-type: application/json' -d '{"title": "one <b>"}' "$at$path" > /dev/null
  done
  # Several workers, connections that wait for each other, and some that are used again.
  curl -s -Z --parallel-immediate --parallel-max 32 "$at/?[1-200]" "$at${!#}?[1-200]" > /dev/null || true
  # Idle long enough for the scheduler's and the reactor's idle paths (timers, parking).
  sleep 5
  kill -TERM -- -$pid
  wait $pid 2>/dev/null || true
  pid=
}
trace hello examples/http_hello.velt 3 / /json
trace app bench/startup_order/app.velt 3 "/?title=a" /todos
python3 -I "$here/order.py" "$out" "${traces[@]}"
