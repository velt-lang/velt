#!/usr/bin/env bash
# Instructions per request of a sigx page server (bench/http/workers/sigx velt-provider) under
# cachegrind: two runs serving N1 and N2 sequential requests of <path>; (Ir(N2)-Ir(N1))/(N2-N1).
# usage: sigx_ir.sh <server binary> <path> [N1] [N2] [port]
set -u
bin=$1 path=$2 n1=${3:-10} n2=${4:-40} port=${5:-3300}
run() {
  local n=$1 log; log=$(mktemp)
  PORT=$port VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$bin" > /dev/null 2> "$log" &
  local p=$!
  for _ in $(seq 600); do curl -sf "http://127.0.0.1:$port/small" -o /dev/null && break; sleep 0.1; done
  for _ in $(seq "$n"); do curl -sf "http://127.0.0.1:$port$path" -o /dev/null; done
  kill -TERM $p; wait $p 2> /dev/null
  sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' "$log" | tr -d ,
  rm -f "$log"
}
a=$(run "$n1"); b=$(run "$n2")
echo "$bin $path n1=$n1 ir=$a n2=$n2 ir=$b per_request=$(( (b - a) / (n2 - n1) ))"
