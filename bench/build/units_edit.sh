#!/usr/bin/env bash
# A debug (or release) body edit of each program, whole-program and by units with std's checked
# unit kept on disk, per stage (#2943 lane B):
#
#   bench/build/units_edit.sh VELT WORK [--release] PROGRAM...
#
# For each program and mode it builds once to fill the build cache and std's unit, then runs
# three body edits (a `console.log` added before the first one) and prints each edit's stage
# times from `--timings` (ms) and the instructions of `velt` and what it starts (`perf stat`
# where allowed, cachegrind with `UNITS_EDIT_CACHEGRIND=1`, else -). Modes:
# - `whole`: the default whole-program check;
# - `units`: `VELT_UNITS=2` with `VELT_UNITS_DISK` (std's unit loaded from disk after the first
#   build, which makes it with `VELT_UNITS_MAKE=1`); the script stops when an edit's build didn't
#   load it.
# The program's file is restored afterwards. Wall-clock is only comparable on an idle machine;
# the instructions are comparable under load.
set -euo pipefail
VELT=$(realpath "$1"); WORK=$2; shift 2
kind=debug
if [ "${1:-}" = --release ]; then kind=release; shift; fi
mkdir -p "$WORK/logs"; WORK=$(realpath "$WORK")
export VELT_BUILD_STAMP=off
counter=none
if command -v perf >/dev/null && perf stat -x, -e instructions:u true 2>&1 >/dev/null \
  | grep -q '^[0-9]'; then
  counter=perf
elif [ "${UNITS_EDIT_CACHEGRIND:-}" = 1 ] && command -v valgrind >/dev/null; then
  counter=cachegrind
fi

run() {
  local log=$WORK/log ins=-
  local args=(build "$file" -o "$WORK/$name.out" --timings -v)
  [ $kind = release ] && args=(build --release "$file" -o "$WORK/$name.out" --timings -v)
  if [ $counter = perf ]; then
    perf stat -x, -e instructions:u -o "$log.perf" "$VELT" "${args[@]}" >/dev/null 2>"$log" \
      || { cat "$log" >&2; return 1; }
    ins=$(awk -F, '/instructions/ { print $1 }' "$log.perf")
  elif [ $counter = cachegrind ]; then
    rm -rf "$WORK/cg"; mkdir -p "$WORK/cg"
    valgrind --tool=cachegrind --cache-sim=no --trace-children=yes \
      --cachegrind-out-file=/dev/null --log-file="$WORK/cg/%p.log" "$VELT" "${args[@]}" \
      >/dev/null 2>"$log" || { cat "$log" >&2; return 1; }
    ins=$(cat "$WORK"/cg/*.log | sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' \
      | tr -d , | awk '{ s += $1 } END { print s }')
  else
    "$VELT" "${args[@]}" >/dev/null 2>"$log" || { cat "$log" >&2; return 1; }
  fi
  cp "$log" "$WORK/logs/$name-$kind-$mode-$state.log"
  awk -v ins="$ins" '
    /^velt: [a-z_]+ +[0-9.]+ ms/ { printf "%s=%.0f ", $2, $3 }
    /std lines loaded/ { lines = $2 }
    END { printf "std_lines=%s instructions=%s\n", lines, ins }' "$log"
}

edit() {
  perl -0pi -e 's/console\.log\(/console.log("edit $$"); console.log(/' "$1"
}

programs=(); start=$PWD
for program in "$@"; do programs+=("$(realpath "$program")"); done
for file in "${programs[@]}"; do
  program=${file#"$start/"}
  dir=$(dirname "$file"); name=$(basename "$file" .velt)
  cp "$file" "$WORK/$name.orig"
  trap 'cp "$WORK/$name.orig" "$file"' EXIT
  cd "$dir"
  for mode in whole units; do
    export VELT_BUILD_CACHE=$WORK/cache-$mode-$kind
    rm -rf "$VELT_BUILD_CACHE" "$WORK/units"
    unset VELT_UNITS VELT_UNITS_DISK
    if [ $mode = units ]; then
      mkdir -p "$WORK/units"
      export VELT_UNITS=2 VELT_UNITS_DISK=$WORK/units
    fi
    # By units the first build makes std's unit: without `VELT_UNITS_MAKE` a build no unit serves
    # is whole-program and makes none.
    state=first
    if [ $mode = units ]; then
      echo "$program $kind $mode first $(VELT_UNITS_MAKE=1 run)"
    else
      echo "$program $kind $mode first $(run)"
    fi
    for i in 1 2 3; do
      edit "$file"; state=edit$i
      echo "$program $kind $mode edit$i $(run)"
      if [ $mode = units ] \
        && ! grep -q "std's unit loaded from disk" "$WORK/logs/$name-$kind-$mode-$state.log"; then
        echo "units_edit.sh: $program edit$i by units didn't load std's unit from disk (a whole-program build)" >&2
        exit 3
      fi
    done
    cp "$WORK/$name.orig" "$file"
  done
  trap - EXIT
done
