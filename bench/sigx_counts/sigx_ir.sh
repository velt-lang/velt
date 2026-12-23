#!/usr/bin/env bash
# Instructions per request of a sigx page server (bench/http/workers/sigx velt-provider) under
# cachegrind: two runs serving N1 and N2 sequential requests of <path>; (Ir(N2)-Ir(N1))/(N2-N1).
# usage: sigx_ir.sh <server binary> <path> [N1] [N2] [port]
set -u
bin=$1 path=$2 n1=${3:-10} n2=${4:-40} port=${5:-3300}
. "$(dirname "$0")/server.sh"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
run() {
  local ir
  serve "$1" "$tmp/log" --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null
  ir=$(sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' "$tmp/log" | tr -d ,)
  [[ $ir ]] || fail "no instruction count from valgrind"
  echo "$ir"
}
a=$(run "$n1") && b=$(run "$n2") || exit 1
echo "$bin $path n1=$n1 ir=$a n2=$n2 ir=$b per_request=$(( (b - a) / (n2 - n1) ))"
