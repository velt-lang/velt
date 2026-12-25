#!/usr/bin/env bash
# Workers that start on demand (std/lang/hooks/sched_workers.velt `startNext`), against a base:
# 1. idle: examples/http_hello.velt at 1, 12 and 48 workers, 3 s after start, 3 starts each:
#    VmRSS, RssAnon and the thread count from /proc (mimalloc's huge pages off, so a start that
#    gets one doesn't hide the rest);
# 2. ramp-up: the TechEmpower server (bench/http/techempower) at 12 workers, idle 2 s, then
#    oha /plaintext -c 64: req/s in the first 250 ms and in the 3 s after, base and head
#    interleaved, ROUNDS rounds; and for the head, the time from the start of load until all
#    workers run (its thread count sampled every 5 ms: 12 workers and the monitor).
# Each side's std and packages with one compiler (std is read at compile time).
# Usage: bench/http/on_demand/run.sh <velt> <base checkout> <head checkout>
# Knobs: ROUNDS (5), OHA (oha). Linux only (/proc). Only stops what it started.
set -uo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../../pinned_zig.sh"

VELT=$1 BASE=$2 HEAD=$3
ROUNDS=${ROUNDS:-5}
OHA=${OHA:-oha}
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
trap 'exit 143' INT TERM

port() { echo $((22000 + RANDOM % 9000)); }

build() { # side checkout file dir: the program built against that checkout's std and packages
  (cd "$2/$4" && VELT_STD="$2/std" VELT_HOME="$WORK/home-$1" "$VELT" build --release "$3" \
    -o "$WORK/$1-${3%.velt}") >"$WORK/build" 2>&1 || { cat "$WORK/build"; exit 1; }
}

listening() { # port: waits until the server listens on it, without connecting (a connection
  # would start the other workers' listeners: http-server's acceptEach)
  for _ in $(seq 200); do
    ss -Hltn "sport = :$1" | grep -q . && return
    sleep 0.05
  done
}

status() { # pid: the counts of /proc/<pid>/status this measures
  grep -E 'VmRSS|RssAnon|Threads' "/proc/$1/status" | tr -s ' \t' ' ' | tr '\n' ' '
}

rps() { # duration port
  "$OHA" --no-tui -z "$1" -c 64 --output-format json "http://127.0.0.1:$2/plaintext" 2>/dev/null |
    python3 -c 'import json, sys; print(round(json.load(sys.stdin)["summary"]["requestsPerSec"]))'
}

for side in base head; do
  [ "$side" = base ] && tree=$BASE || tree=$HEAD
  # The hello server's port is fixed in the example: a copy with a free one.
  p=$(port)
  sed "s/port: 8080/port: $p/" "$tree/examples/http_hello.velt" >"$tree/examples/on_demand_hello.velt"
  build "$side" "$tree" on_demand_hello.velt examples
  rm -f "$tree/examples/on_demand_hello.velt"
  build "$side" "$tree" server.velt bench/http/techempower
done

echo "== idle hello server"
for side in base head; do
  for n in 1 12 48; do
    for r in 1 2 3; do
      MIMALLOC_ALLOW_THP=0 VELT_THREADS=$n setsid "$WORK/$side-on_demand_hello" >/dev/null 2>&1 &
      pid=$!
      sleep 3
      echo "$side workers=$n run=$r $(status $pid)"
      kill -- -$pid
      wait $pid 2>/dev/null
    done
  done
done

echo "== ramp-up, 12 workers"
for r in $(seq "$ROUNDS"); do
  for side in base head; do
    p=$(port)
    VELT_THREADS=12 setsid "$WORK/$side-server" "$p" >/dev/null 2>&1 &
    pid=$!
    listening "$p"
    sleep 2
    idle=$(awk '/Threads/ {print $2}' "/proc/$pid/status")
    cold=$(rps 250ms "$p")
    warm=$(rps 3s "$p")
    echo "round=$r $side threads_idle=$idle first250ms_rps=$cold next3s_rps=$warm"
    kill -- -$pid
    wait $pid 2>/dev/null
  done
done

echo "== head: time from the start of load to all 12 workers (ms:threads)"
for r in $(seq "$ROUNDS"); do
  p=$(port)
  VELT_THREADS=12 setsid "$WORK/head-server" "$p" >/dev/null 2>&1 &
  pid=$!
  listening "$p"
  sleep 1
  t0=$(date +%s%N)
  "$OHA" --no-tui -z 1s -c 64 "http://127.0.0.1:$p/plaintext" >/dev/null 2>&1 &
  load=$!
  line=""
  while kill -0 $load 2>/dev/null; do
    th=$(awk '/Threads/ {print $2}' "/proc/$pid/status")
    line="$line $((($(date +%s%N) - t0) / 1000000)):$th"
    [ "$th" -ge 13 ] && break
    sleep 0.005
  done
  wait $load 2>/dev/null
  echo "run=$r$line"
  kill -- -$pid
  wait $pid 2>/dev/null || true
done
