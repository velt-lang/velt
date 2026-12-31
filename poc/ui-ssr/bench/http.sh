#!/usr/bin/env bash
# Requests a second and p99 of the list page over HTTP, keep-alive, 64 connections. The load
# generator (oha) is on the same machine: with one thread the server has core 0 and oha the other
# three; with four they share the four cores. /hand (Velt) and /static (Node) show what the
# generator and the HTTP server allow. usage: http.sh [seconds] [rounds]
cd "$(dirname "$0")/../out"
oha=${OHA:-/root/tools/bin/oha}; secs=${1:-3}; export NODE_ENV=production PORT=3333
run() { # name path cores command…
  local name=$1 path=$2 cores=$3 load=0-3; shift 3
  [ "$cores" = 0 ] && load=1-3
  taskset -c "$cores" "$@" > server.log 2>&1 & local pid=$!
  sleep 1
  local before; before=$(for p in $pid $(cat /proc/$pid/task/*/children); do awk '/VmRSS/{print $2}' /proc/$p/status; done | awk '{s+=$1} END{print s}')
  taskset -c $load $oha -z 1s -c 64 --no-tui "http://127.0.0.1:$PORT$path" > /dev/null 2>&1
  taskset -c $load $oha -z "${secs}s" -c 64 --no-tui "http://127.0.0.1:$PORT$path" 2>&1 |
    awk -v n="$name" '/Requests\/sec/{r=$2} /99.00%/{p=$3" "$4} /\[200\]/{ok=$2} /Size\/request/{z=$2" "$3} END{printf "%-22s %9.0f/s  p99 %s  %s\n", n, r, p, z}'
  for p in $pid $(cat /proc/$pid/task/*/children); do awk '/VmRSS/{print $2}' /proc/$p/status; done |
    awk -v n="$name" -v b="$before" '{s+=$1} END{printf "%-22s %d MB at rest, %d MB after the load\n", n, b/1024, s/1024}'
  kill $pid; wait $pid 2>/dev/null
}
for r in $(seq "${2:-1}"); do
  for t in 1 4; do
    c=0; [ $t = 4 ] && c=0-3
    run "velt-poc $t" /list $c env VELT_THREADS=$t ./server
    run "velt-poc-b $t" /list $c env VELT_THREADS=$t ./server-b
    run "velt-hand $t" /hand $c env VELT_THREADS=$t ./server
    run "node-sigx $t" /list $c env WORKERS=$t node node/server.mjs
    run "node-static $t" /static $c env WORKERS=$t node node/server.mjs
  done
done
