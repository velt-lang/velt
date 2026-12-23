#!/usr/bin/env bash
# Allocations per request of a sigx page server (symbols kept) under callgrind: calls to mimalloc's
# allocation entry points over N1 and N2 sequential requests of <path>, difference / (N2 - N1).
# usage: sigx_alloc.sh <server with symbols> <path> [N1] [N2] [port]
set -u
bin=$1 path=$2 n1=${3:-5} n2=${4:-15} port=${5:-3302}
here=$(cd "$(dirname "$0")" && pwd)
. "$here/server.sh"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
run() {
  local counts
  serve "$1" "$tmp/log" --tool=callgrind --callgrind-out-file="$tmp/calls"
  counts=$(python3 -I "$here/cg_calls.py" "$tmp/calls") || fail "no counts from callgrind"
  [[ $counts != "0 "* ]] || fail "no allocation calls found: $bin needs its symbols (keepsyms.sh)"
  echo "$counts"
}
first=$(run "$n1") && second=$(run "$n2") || exit 1
read -r a1 r1 f1 <<< "$first"; read -r a2 r2 f2 <<< "$second"
d=$((n2 - n1))
echo "$bin $path allocs/req=$(( (a2 - a1) / d )) reallocs/req=$(( (r2 - r1) / d )) frees/req=$(( (f2 - f1) / d ))"
