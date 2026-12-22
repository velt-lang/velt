#!/usr/bin/env bash
# TechEmpower routes by worker count (#2729): Velt, axum 0.8 and xitca-web, at WORKERS workers
# each (VELT_THREADS, TOKIO_WORKER_THREADS, xitca's worker_threads). The runs are interleaved:
# every round measures each server and route once; the best req/s of RUNS rounds is reported,
# with that run's p99 and server CPU per request (user and system microseconds, all threads),
# all runs' req/s and the 1-minute load average before the round (WALL=0 skips these rounds).
# Then instructions per request (cachegrind) at each of IR_WORKERS workers (IR=0 skips it).
# Usage: SERVER_CPUS=0,1,6,7 CLIENT_CPUS=2-5 bench/http/techempower/scaling.sh
# Knobs: those of bench/http/lib.sh, plus WORKERS (1 4 8), ROUTES, SERVERS (velt axum xitca;
#        also velt-std: VELT_SCHEDULER=std, which only compilers before the executor in Velt
#        read), RUST_TARGET_DIR (cargo target dir for axum and xitca), IR, IR_WORKERS (1),
#        WALL (1), SERVER_SRC (the Velt server's source; default server.velt next to this
#        script, e.g. an older release's copy to measure it with its own compiler in VELT).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
source "$HERE/../lib.sh"
WORKERS="${WORKERS:-1 4 8}"
ROUTES="${ROUTES:-plaintext json fortunes}"
SERVERS="${SERVERS:-velt axum xitca}"
RUST_TARGET_DIR="${RUST_TARGET_DIR:-$WORK/rust-target}"
IR="${IR:-1}"
IR_WORKERS="${IR_WORKERS:-1}"
WALL="${WALL:-1}"
SERVER_SRC="${SERVER_SRC:-$HERE/server.velt}"

echo "building..." >&2
if [[ " $SERVERS " == *" velt "* ]]; then
  "$VELT" build --release "$SERVER_SRC" -o "$WORK/velt" >&2
fi
if [[ " $SERVERS " == *" velt-std "* ]]; then
  VELT_SCHEDULER=std "$VELT" build --release "$SERVER_SRC" -o "$WORK/velt-std" >&2
fi
for b in axum xitca; do
  if [[ " $SERVERS " == *" $b "* ]]; then
    (cd "$HERE/$b" && CARGO_TARGET_DIR="$RUST_TARGET_DIR" cargo build --release -q) >&2
  fi
done

# Prints the command line of server $1 with $2 workers on port $PORT.
server_cmd() {
  case "$1" in
    velt) echo "env VELT_THREADS=$2 $WORK/velt $PORT" ;;
    velt-std) echo "env VELT_SCHEDULER=std VELT_THREADS=$2 $WORK/velt-std $PORT" ;;
    axum) echo "env TOKIO_WORKER_THREADS=$2 $RUST_TARGET_DIR/release/techempower-axum $PORT" ;;
    xitca) echo "$RUST_TARGET_DIR/release/techempower-xitca $PORT $2" ;;
  esac
}

if [ "$WALL" = "1" ]; then
  declare -A ALL BEST
  echo "| workers | server | route | req/s (best of $RUNS) | p99 | user µs/req | sys µs/req | all runs req/s | load before rounds |"
  echo "|---|---|---|---|---|---|---|---|---|"
  for w in $WORKERS; do
    loads=""
    for r in $(seq 1 "$RUNS"); do
      loads="$loads $(load1)"
      for s in $SERVERS; do
        PORT="$(random_port)"
        # shellcheck disable=SC2046
        start_server /plaintext $(server_cmd "$s" "$w")
        pid="$STARTED_PID"
        for route in $ROUTES; do
          url="http://127.0.0.1:$PORT/$route"
          warm "$url"
          read -r rps p99 ok user sys < <(measure_cpu "$url" "$pid")
          [ "$ok" = "1.0" ] || echo "warning: $s /$route success rate $ok" >&2
          k="$w $s $route"
          ALL[$k]="${ALL[$k]:-} $rps"
          if [ -z "${BEST[$k]:-}" ] || [ "$rps" -gt "${BEST[$k]%% *}" ]; then
            BEST[$k]="$rps $p99 $user $sys"
          fi
        done
        stop_server "$pid"
      done
    done
    for s in $SERVERS; do
      for route in $ROUTES; do
        k="$w $s $route"
        read -r rps p99 user sys <<<"${BEST[$k]}"
        echo "| $w | $s | /$route | $rps | ${p99} ms | $user | $sys |${ALL[$k]} |$loads |"
      done
    done
  done
  echo
fi

if [ "$IR" = "1" ]; then
  echo "| workers | server | route | instructions per request (cachegrind) |"
  echo "|---|---|---|---|"
  for w in $IR_WORKERS; do
    for s in $SERVERS; do
      for route in $ROUTES; do
        PORT="$(random_port)"
        # shellcheck disable=SC2046
        ir="$(ir_per_request "/$route" 2000 12000 $(server_cmd "$s" "$w"))"
        echo "| $w | $s | /$route | $ir |"
      done
    done
  done
fi
