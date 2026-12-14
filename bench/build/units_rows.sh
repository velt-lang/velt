#!/usr/bin/env bash
# The rows of a check and a build by units against whole-program (#2943 U5): each program checked
# or built whole-program and by units (`VELT_UNITS=2`, std's unit kept in `VELT_UNITS_DISK`), with
# one compiler, in these states of the caches:
#
#   cold      nothing kept
#   prewarm   std's unit kept, the build cache empty (units only; a cold check by units makes no
#             unit, so it is made first, uncounted, as `velt cache warm` makes it)
#   warm      the same command again
#   body      a `console.log` added to `main` (builds only)
#   stdedit   warm, then a comment added to a std file the program doesn't import (checks only)
#
#   bench/build/units_rows.sh CHECKOUT VELT WORK SIGX ROW...    ROW = program:mode
#
# program is hello, todo, all_std or sigx (SIGX: a checkout of sigx's core repository); mode is
# check, debug or release. Prints `program mode state which rc=<velt's exit code> ins=<instructions
# retired by velt and the processes it starts, clang and the linker left out> errors=<count>`, and
# for units `unit=served|whole`. Instructions (cachegrind) compare under load; compare base
# and head from the same machine.
#
# A check by units that no unit on disk serves is a whole-program check and makes no unit unless
# `VELT_UNITS_MAKE=1` is set, saying so only on stderr: a units row so measured is a whole-program
# row. The script stops (exit 3) when a prewarm, warm or body run didn't load std's unit from disk.
# The cold row makes no unit and stdedit's unit is stale (another std key), so their rows are
# whole-program by design (`unit=whole`).
set -u
R=$(realpath "$1") V=$(realpath "$2") W=$3 SIGX=$4
shift 4
mkdir -p "$W"
W=$(realpath "$W")
export VELT_THREADS=1 VELT_SEMA_THREADS=1 VELT_BUILD_STAMP=off
one() { # program mode state which
  local out=$W/$1-$2-$4
  unset VELT_UNITS VELT_UNITS_DISK VELT_UNITS_MAKE
  if [ "$4" = units ]; then
    export VELT_UNITS=2 VELT_UNITS_DISK=$out.units
  fi
  export VELT_BUILD_CACHE=$out.cache VELT_STD=$out.std
  local cmd
  case $2 in
    check) cmd=("$V" check "$file") ;;
    debug) cmd=("$V" build "$file" -o "$out.exe") ;;
    release) cmd=("$V" build --release "$file" -o "$out.exe") ;;
  esac
  mkdir -p "$out.cache" "$out.units"
  rm -rf "$W/cg"
  mkdir "$W/cg"
  valgrind --tool=cachegrind --cache-sim=no --trace-children=yes \
    '--trace-children-skip=*clang*,*/ld*,*/cc,*/gcc,*collect2,*lld*' \
    --cachegrind-out-file=/dev/null --log-file="$W/cg/%p" "${cmd[@]}" > "$out.log" 2>&1
  local rc=$? ins
  ins=$(cat "$W"/cg/* | sed -n 's/.*I *refs: *\([0-9,]*\).*/\1/p' | tr -d , | awk '{s+=$1} END {print s}')
  local unit=
  if [ "$4" = units ]; then
    if grep -q "std's unit loaded from disk" "$out.log"; then
      unit=served
    else
      unit=whole
    fi
    unit=" unit=$unit"
  fi
  echo "$1 $2 $3 $4 rc=$rc ins=$ins errors=$(grep -c 'error:' "$out.log")$unit"
  case "$4 $3 $unit" in
    "units prewarm unit=whole" | "units warm unit=whole" | "units body unit=whole")
      echo "units_rows.sh: the $3 run by units was checked whole-program (no std unit loaded); see $out.log" >&2
      exit 3 ;;
  esac
}
# Add a `console.log` as the first statement of `main` in file $1 (at its end without a `main`).
edit_main() {
  awk '!done && /function main\(/ && /\{[[:space:]]*$/ { print; print "  console.log(\"bench edit\");"; done = 1; next }
       { print }
       END { if (!done) print "console.log(\"bench edit\");" }' "$1" > "$W/edited.src"
  cp "$W/edited.src" "$1"
}
for row in "$@"; do
  p=${row%:*} m=${row#*:}
  for w in whole units; do
    out=$W/$p-$m-$w
    rm -rf "$out".*
    cp -r "$R/std" "$out.std"
    case $p in
      hello) file=$R/bench/build/programs/hello.velt ;;
      todo) file=$R/examples/apps/todo-api/src/main.velt ;;
      all_std) file=$R/bench/compile/all_std.velt ;;
      sigx) file=$SIGX/packages/runtime-core/src/component.ts ;;
      *) echo "unknown program $p" >&2; exit 2 ;;
    esac
    # all_std: every std definition checked, as bench/compile counts it.
    if [ "$p" = all_std ]; then export VELT_CHECK_ALL_STD=1; else unset VELT_CHECK_ALL_STD; fi
    cd "$(dirname "$file")"
    one "$p" "$m" cold $w
    if [ $w = units ]; then
      if ! ls "$out.units"/*.unit > /dev/null 2>&1; then
        VELT_UNITS=2 VELT_UNITS_DISK=$out.units VELT_UNITS_MAKE=1 VELT_BUILD_CACHE=$W/make.cache \
          VELT_STD=$out.std "$V" check "$file" > "$out.make.log" 2>&1
        rm -rf "$W/make.cache"
      fi
      rm -rf "$out.cache"
      one "$p" "$m" prewarm units
    fi
    one "$p" "$m" warm $w
    if [ "$m" != check ]; then
      cp "$file" "$W/kept.src"
      # An interrupted run leaves the program as it was.
      trap 'cp "$W/kept.src" "$file"' EXIT
      trap 'exit 130' INT TERM
      edit_main "$file"
      one "$p" "$m" body $w
      cp "$W/kept.src" "$file"
      trap - EXIT INT TERM
    fi
    if [ "$m" = check ]; then
      echo "// edited" >> "$out.std/net/pair.velt"
      one "$p" "$m" stdedit $w
    fi
    rm -rf "$out.std" "$out.cache"
  done
done
