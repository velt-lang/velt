#!/usr/bin/env bash
# `velt dev` (the JIT): time to the program's first output, cold (empty caches) and warm, and the
# time of one reload after an edit, from `velt dev -v`'s stage timings. Each run is stopped by
# `timeout`.
#   dev_measure.sh VELT STD WORK PROG
set -uo pipefail
VELT=$1
STD=$2
W=$3
PROG=$4
mkdir -p "$W"
cd "$W"
export VELT_STD=$STD
run() { # $1: cache dir; prints ms to the first line of output, and the -v log to $W/log
  local s e
  s=$(date +%s%N)
  VELT_HOME=$1/home VELT_BUILD_CACHE=$1/bc timeout 20 "$VELT" dev -v "$PROG" >"$W/out" 2>"$W/log" &
  local pid=$!
  until [ -s "$W/out" ] || ! kill -0 "$pid" 2>/dev/null; do sleep 0.005; done
  e=$(date +%s%N)
  echo $(((e - s) / 1000000))
  # An edit, then the reload's timings.
  sed -i 's/Hello/Hallo/; s/"ab"/"cd"/' "$PROG"
  sleep 3
  kill "$pid" 2>/dev/null
  wait "$pid" 2>/dev/null
}
cp "$PROG" "$PROG.orig"
rm -rf "$W/cold"
cold=$(run "$W/cold")
cp "$W/log" "$W/log-cold"
cp "$PROG.orig" "$PROG"
warm=$(run "$W/warm")
cp "$PROG.orig" "$PROG"
warm=$(run "$W/warm")
cp "$PROG.orig" "$PROG"
echo "velt-dev $PROG first-output-ms cold=$cold warm=$warm"
grep -iE 'total|reload|restart|compile|check|lower|finalize' "$W/log" | tail -12
