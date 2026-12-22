#!/usr/bin/env bash
# Resident memory per held keep-alive connection (Linux), against a base: the server (server.velt)
# with one worker, N connections opened, each after one /plaintext request, and held open;
# (RSS after - RSS before) / N from /proc, with the server's open descriptors as the check that
# every connection is still open. Each side's http-server and std with one compiler (std is read
# at compile time), base and head alternating.
# Usage: bench/http/memory/run.sh <velt> <base checkout> <head checkout> [runs]
# Knobs: N (1000 10000: one or more counts), WORKERS (1), SETTLE (5: seconds the connections
# are held idle before RSS is read, more than the 2.5 s within which the server gives idle buffers back).
# Needs python3 and curl. Only stops what it started.
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
VELT=$1 BASE=$2 HEAD=$3 RUNS=${4:-2}
COUNTS=${N:-"1000 10000"} WORKERS=${WORKERS:-1}
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
trap 'exit 143' INT TERM

build() { # side checkout: this folder, against that checkout's http-server and std
  local dir="$WORK/$1/bench/http/memory"
  mkdir -p "$dir" "$WORK/$1/packages/http-server"
  tar -C "$2/packages/http-server" --exclude=./target -cf - . |
    tar -C "$WORK/$1/packages/http-server" -xf -
  cp "$HERE/package.velt" "$HERE/server.velt" "$HERE/velt.lock.json" "$dir/"
  (cd "$dir" && VELT_STD="$2/std" "$VELT" build --release server.velt -o "$WORK/srv-$1") \
    >/dev/null 2>"$WORK/build-$1" || { cat "$WORK/build-$1"; exit 1; }
}

measure() { # side n: bytes per held connection, and the descriptors open
  local port=$((12000 + RANDOM % 8000)) n=$2
  VELT_THREADS=$WORKERS setsid "$WORK/srv-$1" "$port" >/dev/null 2>&1 &
  local pid=$!
  for _ in $(seq 200); do
    curl -s -o /dev/null "http://127.0.0.1:$port/plaintext" && break
    sleep 0.1
  done
  python3 "$HERE/hold.py" "$port" 20 < <(sleep 2) >/dev/null
  local r0 r1 fds
  r0=$(awk '/^VmRSS/ {print $2}' "/proc/$pid/status")
  mkfifo "$WORK/fifo"
  python3 "$HERE/hold.py" "$port" "$n" <"$WORK/fifo" >"$WORK/held" &
  local h=$!
  exec 9>"$WORK/fifo"
  for _ in $(seq 1200); do
    grep -q ready "$WORK/held" 2>/dev/null && break
    sleep 0.1
  done
  sleep "${SETTLE:-5}"
  r1=$(awk '/^VmRSS/ {print $2}' "/proc/$pid/status")
  fds=$(ls "/proc/$pid/fd" | wc -l)
  exec 9>&-
  wait "$h"
  rm -f "$WORK/fifo"
  kill -- -"$pid" 2>/dev/null
  wait "$pid" 2>/dev/null
  echo "$(((r1 - r0) * 1024 / n)) fds=$fds $(cat "$WORK/held")"
}

ulimit -n 30000
build base "$BASE"
build head "$HEAD"
for n in $COUNTS; do
  for r in $(seq "$RUNS"); do
    echo "n=$n run$r base $(measure base "$n")"
    echo "n=$n run$r head $(measure head "$n")"
  done
done
