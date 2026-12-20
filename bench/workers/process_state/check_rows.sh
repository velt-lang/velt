#!/usr/bin/env bash
# Instructions (cachegrind `I refs`) of `velt check` of programs that install on the workers, and
# of one that doesn't, base against head (#5224 E1): whole program and by units (VELT_UNITS=2,
# the units made first). One thread, prebuilt hooks off on both sides, each side with its own
# VELT_HOME under a temporary directory; one warm-up run, then the counted run.
# Usage: bench/workers/process_state/check_rows.sh <base velt> <base std> <head velt> <head std>
#   Run from the repository root (the programs are its goldens).
set -uo pipefail
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
run() { # velt std home units file [wrapper...]
  local v=$1 s=$2 h=$3 u=$4 f=$5 mode
  shift 5
  # Any VELT_UNITS, even empty, checks by units: a whole-program row has none.
  if [ -n "$u" ]; then mode="VELT_UNITS=$u"; else mode="-u VELT_UNITS"; fi
  (cd "$(dirname "$f")" && env $mode VELT_PREBUILT_HOOKS=0 VELT_THREADS=1 VELT_STD="$s" VELT_HOME="$h" \
    "$@" "$v" check "$(basename "$f")")
}
instr() { # velt std home units file
  run "$@" valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null 2>&1 >/dev/null |
    grep -oE "I\s+refs:\s+[0-9,]+" | tr -d ', ' | sed 's/Irefs://'
}
progs="tests/golden/std/isolate_app_state_read.velt tests/golden/std/isolate_app_state_read_calls.velt tests/golden/std/workers/process_state.velt tests/golden/m1/hello.velt"
for units in "" 2; do
  for p in $progs; do
    for side in base head; do
      if [ $side = base ]; then v=$1 s=$2; else v=$3 s=$4; fi
      home="$WORK/home-$side-${units:-0}"
      mkdir -p "$home"
      f="$PWD/$p"
      if [ -n "$units" ]; then
        (cd "$(dirname "$f")" && env VELT_PREBUILT_HOOKS=0 VELT_THREADS=1 VELT_STD="$s" VELT_HOME="$home" \
          VELT_UNITS=2 VELT_UNITS_MAKE=1 "$v" check "$(basename "$f")" >/dev/null 2>&1)
      fi
      run "$v" "$s" "$home" "$units" "$f" >/dev/null 2>&1
      echo "units=${units:-0} $p $side $(instr "$v" "$s" "$home" "$units" "$f")"
    done
  done
done
