#!/usr/bin/env bash
# http-server at two commits, on the same loads: small pages and the tree page at full load, small
# pages with one request in 50 that computes for several ms, and small pages at a fixed rate.
#   move_rows.sh <velt> <base commit> <head commit> <server cores> <generator cores> [rounds]
#   poc/ssr-cores/http/move_rows.sh ~/.velt/bin/velt origin/main origin/claude/http-server-connections-move 0-3 4-7
# <velt> builds both; VELT_ZIG names the pinned zig. Worker counts: 1, half and all of the server's
# cores. A thread of the generator runs on each of its cores.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
velt=$1 base=$2 head=$3 rounds=${6:-5}
list() { python3 -c 'import sys; print(",".join(str(c) for p in sys.argv[1].split(",") for c in range(int(p.split("-")[0]), int(p.split("-")[-1]) + 1)))' "$1"; }
server=$(list "$4")
GENERATOR_CORES=$(list "$5")
export GENERATOR_CORES
n=$(tr ',' '\n' <<<"$server" | wc -l)
workers=$(printf '1\n%s\n%s\n' $(((n + 1) / 2)) "$n" | sort -nu | paste -sd,)
work=$(mktemp -d)
trap 'echo "programs: $work"' EXIT
for side in base head; do
  mkdir -p "$work/$side/src/poc"
  (cd "$here/../.." && git archive "${!side}" packages/http-server | tar -xm -C "$work/$side/src")
  cp -r "$here" "$work/$side/src/poc/ssr-cores"
  (cd "$work/$side/src/poc/ssr-cores" && "$velt" build --release http/server.velt -o "$work/$side/server")
done
clang -O2 -pthread -o "$work/load" "$here/load/load.c" -lm
echo "base $(git -C "$here" rev-parse --short "$base"), head $(git -C "$here" rev-parse --short "$head")"
rows() { python3 "$here/http/rows.py" "$work" "$rounds" "$1" "$2" "$server" "$3" base:server/fast/shared/place,head:server/fast/shared/place "$workers"; }
echo "## full load"
rows "${FULL_MS:-600}" 64 /small,/tree
rate=$((n * 2000))
echo "## $rate requests/s, 1 in 50 slow"
LOAD_RATE=$rate rows "${RATE_MS:-1500}" $((16 * n)) /small+/heavy:50
rate=$((n * 20000))
echo "## $rate requests/s, small only"
LOAD_RATE=$rate rows "${RATE_MS:-1500}" $((16 * n)) /small
