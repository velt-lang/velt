#!/usr/bin/env bash
# What two compilers cost checking programs, and how often each checks the whole program (#5671):
# instructions of `velt check` (cachegrind, VELT_THREADS=1), and the rounds
# (VELT_SEMA_TIMINGS=1: the sum of the `xN` totals of the `velt-sema:   round:` lines; the
# first check of the program and of the generated code's generator included).
# Linux only (valgrind). A program is any file `velt check` takes; both compilers read one std.
#
#   bench/compile/check_rounds_ab.sh BASE_VELT HEAD_VELT STD PROGRAM...
#
# sigx's runtime-core: a checkout of signalxjs/core with a package.velt and a file that imports
# packages/runtime-core/src/index. A program of N lines: bench/compile/scale/app.py N DIR.
set -uo pipefail
[ $# -ge 4 ] || {
  echo "usage: bench/compile/check_rounds_ab.sh BASE_VELT HEAD_VELT STD PROGRAM..." >&2
  exit 2
}
base=$1 head=$2
export VELT_STD=$3 VELT_THREADS=1
shift 3
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
count() { # velt side program
  # Once before, so std's unit and the generated code are kept as in a second check of a program.
  VELT_HOME=$work/$2 "$1" check "$3" >/dev/null 2>&1
  VELT_HOME=$work/$2 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    "$1" check "$3" 2>&1 >/dev/null | grep -oP 'I\s+refs:\s+\K[\d,]+' | tail -1 | tr -d ,
}
rounds() {
  VELT_HOME=$work/$2 VELT_SEMA_TIMINGS=1 "$1" check "$3" 2>&1 >/dev/null |
    awk '/^velt-sema:   round: / && $NF ~ /^x[0-9]+$/ { n += substr($NF, 2) } END { print n + 0 }'
}
printf '%-50s %16s %16s %8s  %s\n' program base head change "rounds base/head"
for p in "$@"; do
  count "$base" base "$p" >"$work/b" &
  count "$head" head "$p" >"$work/h" &
  wait
  b=$(cat "$work/b") h=$(cat "$work/h")
  pct=$(awk -v a="${b:-0}" -v b="${h:-0}" 'BEGIN { if (a > 0) printf "%+.2f%%", (b - a) * 100 / a; else print "?" }')
  printf '%-50s %16s %16s %8s  %s/%s\n' "${p: -50}" "${b:-?}" "${h:-?}" "$pct" \
    "$(rounds "$base" base "$p")" "$(rounds "$head" head "$p")"
done
