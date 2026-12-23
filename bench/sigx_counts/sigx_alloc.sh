#!/usr/bin/env bash
# Allocations per request of a sigx page server (symbols kept) under callgrind: calls to mimalloc's
# allocation entry points over N1 and N2 sequential requests of <path>, difference / (N2 - N1).
# usage: sigx_alloc.sh <server with symbols> <path> [N1] [N2] [port]
set -u
bin=$1 path=$2 n1=${3:-5} n2=${4:-15} port=${5:-3302}
here=$(cd "$(dirname "$0")" && pwd)
run() {
  local n=$1 out; out=$(mktemp)
  PORT=$port VELT_THREADS=1 valgrind --tool=callgrind --callgrind-out-file="$out" "$bin" > /dev/null 2>&1 &
  local p=$!
  for _ in $(seq 900); do curl -sf "http://127.0.0.1:$port/small" -o /dev/null && break; sleep 0.1; done
  for _ in $(seq "$n"); do curl -sf "http://127.0.0.1:$port$path" -o /dev/null; done
  kill -TERM $p; wait $p 2> /dev/null
  python3 -I "$here/cg_calls.py" "$out"; rm -f "$out"
}
read -r a1 r1 f1 < <(run "$n1"); read -r a2 r2 f2 < <(run "$n2")
d=$((n2 - n1))
echo "$bin $path allocs/req=$(( (a2 - a1) / d )) reallocs/req=$(( (r2 - r1) / d )) frees/req=$(( (f2 - f1) / d ))"
