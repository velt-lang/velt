#!/usr/bin/env bash
# The instructions per request of the TechEmpower server (bench/http/techempower) when it waits for
# every request, against a base (cachegrind `I refs`): a client sends each request PAUSE ms after
# the previous answer (client.py), on CONNS connections, at WORKERS workers;
# (instructions at N2 requests - at N1) / (N2 - N1), base and head interleaved, each side's std and
# http-server with one compiler (std is read at compile time). bench/http/serve_cost answers the
# next request before the server waits for it under valgrind, so it doesn't show this path.
# Usage: bench/http/wait_cost/run.sh <velt> <base checkout> <head checkout> [runs]
# Knobs: WORKERS (1), CONNS (1), PAUSE (3), N1 (200), N2 (1200).
# Prints each run and the medians. Needs valgrind and python3. Only stops what it started.
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
VELT=$1 BASE=$2 HEAD=$3 RUNS=${4:-3}
WORKERS=${WORKERS:-1} CONNS=${CONNS:-1} PAUSE=${PAUSE:-3} N1=${N1:-200} N2=${N2:-1200}
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
trap 'exit 143' INT TERM

build() { # side checkout: the server against that checkout's http-server and std
  VELT_STD="$2/std" "$VELT" build --release "$2/bench/http/techempower/server.velt" \
    -o "$WORK/srv-$1" >/dev/null 2>"$WORK/build-$1" || { cat "$WORK/build-$1"; exit 1; }
}

total() { # exe n: the instructions the server ran in all; empty if it didn't start
  local exe=$1 n=$2 port=$((12000 + RANDOM % 8000))
  VELT_THREADS=$WORKERS valgrind --vgdb=no --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "$exe" "$port" >/dev/null 2>"$WORK/cg" &
  local pid=$!
  for _ in $(seq 400); do
    curl -s -o /dev/null "http://127.0.0.1:$port/plaintext" && break
    kill -0 "$pid" 2>/dev/null || return
    sleep 0.25
  done
  python3 "$HERE/client.py" "$port" "$n" "$PAUSE" "$CONNS" >&2
  kill -TERM "$pid"
  wait "$pid" 2>/dev/null
  grep -oE "I\s+refs:\s+[0-9,]+" "$WORK/cg" | tr -d ', ' | sed 's/Irefs://'
}

one() { # exe: instructions per request
  local a b
  a=$(total "$1" "$N1")
  b=$(total "$1" "$N2")
  [ -n "$a" ] && [ -n "$b" ] || { echo "no measurement: the server didn't start" >&2; exit 1; }
  echo $(((b - a) / (N2 - N1)))
}

build base "$BASE"
build head "$HEAD"
bases=()
heads=()
for r in $(seq "$RUNS"); do
  x=$(one "$WORK/srv-base")
  y=$(one "$WORK/srv-head")
  echo "run$r base=$x head=$y"
  bases+=("$x")
  heads+=("$y")
done
python3 - "${bases[*]}" "${heads[*]}" <<'PY'
import statistics, sys
b = [int(x) for x in sys.argv[1].split()]
h = [int(x) for x in sys.argv[2].split()]
mb, mh = statistics.median(b), statistics.median(h)
print(f"runs {len(b)}/{len(h)} base {mb:.0f} (spread {max(b) - min(b)}) "
      f"head {mh:.0f} (spread {max(h) - min(h)}) {100 * (mh - mb) / mb:+.1f}%")
PY
