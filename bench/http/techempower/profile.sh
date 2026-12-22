#!/usr/bin/env bash
# Where server.velt's instructions go, per route: builds it with `--release -g` (symbols and line
# tables, the same code), runs it under cachegrind with one worker, serves N requests on 8
# connections, stops it and prints cg_annotate's function summary. Start-up is included: compare
# routes with `cg_annotate --diff` on the kept output files to see a route's own cost.
# Usage: bench/http/techempower/profile.sh   (Linux; needs valgrind, oha, curl)
# Knobs: those of bench/http/lib.sh (VELT, OHA), ROUTES (plaintext json fortunes), N (20000),
#        OUT (directory for cg-<route>.out and cg-<route>.txt; default: a temp dir, removed),
#        THRESHOLD (cg_annotate's, 0.5), SERVER_SRC (as scaling.sh).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
source "$HERE/../lib.sh"
ROUTES="${ROUTES:-plaintext json fortunes}"
N="${N:-20000}"
OUT="${OUT:-$WORK}"
THRESHOLD="${THRESHOLD:-0.5}"
SERVER_SRC="${SERVER_SRC:-$HERE/server.velt}"
mkdir -p "$OUT"

"$VELT" build --release -g "$SERVER_SRC" -o "$WORK/velt" >&2
for route in $ROUTES; do
  PORT="$(random_port)"
  READY_TENTHS=600 start_server /plaintext env VELT_THREADS=1 valgrind --tool=cachegrind \
    --cache-sim=no --cachegrind-out-file="$OUT/cg-$route.out" "$WORK/velt" "$PORT"
  pid="$STARTED_PID"
  fire "http://127.0.0.1:$PORT/$route" "$N" 8
  # SIGTERM: cachegrind writes its output when the program ends by a signal too.
  stop_server "$pid" TERM
  cg_annotate --no-annotate --threshold="$THRESHOLD" "$OUT/cg-$route.out" >"$OUT/cg-$route.txt"
  echo "== /$route ($N requests)"
  sed -n '/PROGRAM TOTALS/,$p' "$OUT/cg-$route.txt"
done
