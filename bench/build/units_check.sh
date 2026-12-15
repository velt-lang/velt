#!/usr/bin/env bash
# `velt check` of each program, whole-program and by units with std's checked unit loaded from
# disk (`VELT_UNITS=2`, `VELT_UNITS_DISK`; a first check with `VELT_UNITS_MAKE=1` fills it: without
# it a check no unit serves is whole-program and makes none, and the script stops when the measured
# check didn't load the unit), in instructions retired by
# `velt` (cachegrind, so they compare under load) and wall-clock sema time from `-v` (#2943
# lane B):
#
#   bench/build/units_check.sh VELT WORK PROGRAM...
#
# Prints one line per program and mode: `instructions=` and the `sema`/`parse` lines of `-v`
# (valgrind's times: compare the instructions).
set -euo pipefail
VELT=$(realpath "$1"); WORK=$2; shift 2
mkdir -p "$WORK"; WORK=$(realpath "$WORK")
export VELT_BUILD_STAMP=off VELT_BUILD_CACHE=$WORK/cache
programs=(); start=$PWD
for p in "$@"; do programs+=("$(realpath "$p")"); done
count() {
  rm -rf "$WORK/cg"; mkdir -p "$WORK/cg"
  valgrind --tool=cachegrind --cache-sim=no --trace-children=yes \
    --cachegrind-out-file=/dev/null --log-file="$WORK/cg/%p.log" "$VELT" check -v "$1" \
    >/dev/null 2>"$WORK/log" || { cat "$WORK/log" >&2; return 1; }
  local ins
  ins=$(cat "$WORK"/cg/*.log | sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' \
    | tr -d , | awk '{ s += $1 } END { print s }')
  printf 'instructions=%s %s\n' "$ins" \
    "$(awk '/^velt: (parse|sema) / { printf "%s=%.0f ", $2, $3 } /unit loaded from disk/ { printf "unit=loaded " }' "$WORK/log")"
}
for file in "${programs[@]}"; do
  program=${file#"$start/"}
  cd "$(dirname "$file")"
  unset VELT_UNITS VELT_UNITS_DISK
  "$VELT" check "$file" >/dev/null 2>&1 || true
  echo "$program whole $(count "$file")"
  rm -rf "$WORK/units"
  export VELT_UNITS=2 VELT_UNITS_DISK=$WORK/units
  VELT_UNITS_MAKE=1 "$VELT" check "$file" >/dev/null 2>&1 || true
  row=$(count "$file")
  echo "$program units $row"
  case $row in
    *unit=loaded*) ;;
    *) echo "units_check.sh: $program by units didn't load std's unit from disk (a whole-program check)" >&2
       exit 3 ;;
  esac
  cd "$start"
done
