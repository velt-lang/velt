#!/usr/bin/env bash
# `velt dev` start-up and reload, base against head (#2196: the JIT's library of prebuilt hook
# objects). For each program (hello, and app10k from bench/compile/scale/app.py 10000):
#   cold   the first start with the hook objects in the build cache (as `velt cache warm` or an
#          installed toolchain leaves them) and no library yet: the head links it here;
#   warm   a start with everything from the cold start in place;
#   reload one in-place edit of the program, timed by `velt dev -v` ("reloaded in").
# Each value is `velt dev -v`'s own "started in" / "reloaded in", best of N runs, base and head
# interleaved. The objects are stored by each side's `velt` (their keys name the compiler).
#
#   dev_rows.sh BASE_VELT HEAD_VELT STD WORK [N=5]
#
# STD is the std both sides read (VELT_STD). WORK is a scratch directory; its contents are
# replaced. Needs python3 (the app generator) and clang (the hook objects). Runs on Linux and
# macOS, and on Windows under Git Bash (a library there since #4281: a DLL importing from velt.exe).
set -euo pipefail
BASE=$1
HEAD=$2
STD=$3
W=$4
N=${5:-5}
HERE=$(cd "$(dirname "$0")" && pwd)
export VELT_STD=$STD
mkdir -p "$W"
cd "$W"
mkdir -p progs
printf 'function main() {\n  console.log("Hello, Velt!");\n}\n' >progs/hello.velt
# Windows installs Python as `python`.
PY=$(command -v python3 || command -v python)
[ -d progs/app10k ] || "$PY" "$HERE/../compile/scale/app.py" 10000 progs/app10k >/dev/null
# The edit a reload measures: the last line of the entry file holding a string literal (a
# `console.log` in `main`, not an import), changed in place.
edit() {
  local new last
  last=$(grep -n '"' "$1" | tail -1 | cut -d: -f1)
  new=$(awk -v n="$last" 'NR == n { sub(/"/, "\"~") } 1' "$1")
  printf '%s\n' "$new" >"$1"
}
# Wait until the log `$1` has a line matching `$2` (at most 600 s); print its milliseconds.
wait_ms() {
  local i
  for i in $(seq 6000); do
    if grep -qE "$2" "$1" 2>/dev/null; then
      grep -E "$2" "$1" | tail -1 | sed -E 's/.* in ([0-9]+) ms.*/\1/'
      return
    fi
    sleep 0.1
  done
  echo "timeout"
}
# One `velt dev` of program dir `$3`'s file `$4` by velt `$1` (side `$5`), with cache dir `$2`:
# prints "<started-ms> <reloaded-ms>".
one() {
  local velt=$1 cache=$2 dir=$3 file=$4 side=$5 log pid start reload
  log=$W/log.$$
  rm -f "$log"
  cp "$dir/$file" "$dir/$file.orig"
  (cd "$dir" && VELT_HOME=$cache/home VELT_BUILD_CACHE=$cache/bc exec "$velt" dev -v "$file" \
    >/dev/null 2>"$log") &
  pid=$!
  start=$(wait_ms "$log" 'velt dev: started in')
  wait_ms "$log" 'waiting for changes' >/dev/null
  edit "$dir/$file"
  reload=$(wait_ms "$log" 'velt dev: reloaded in|hot-swapped|restarted')
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  mv "$dir/$file.orig" "$dir/$file"
  cp "$log" "$W/last-$side-$file.log"
  echo "$start $reload"
}
min() { sort -n | head -1; }
for prog in hello app10k; do
  if [ "$prog" = hello ]; then dir=$W/progs file=hello.velt; else dir=$W/progs/app10k file=main.velt; fi
  for side in base head; do
    velt=$BASE
    [ "$side" = head ] && velt=$HEAD
    # The hook objects, stored once per side as a debug build stores them when asked.
    if [ ! -d "$W/filled-$side-$prog" ]; then
      (cd "$dir" && VELT_HOME=$W/filled-$side-$prog/home VELT_BUILD_CACHE=$W/filled-$side-$prog/bc \
        VELT_PREBUILT_HOOKS=fill "$velt" build "$file" -o "$W/fill-out" >/dev/null 2>&1)
    fi
  done
  : >"$W/$prog.rows"
  for _ in $(seq "$N"); do
    for side in base head; do
      velt=$BASE
      [ "$side" = head ] && velt=$HEAD
      run=$W/run-$side-$prog
      rm -rf "$run"
      cp -R "$W/filled-$side-$prog" "$run"
      read -r cs cr < <(one "$velt" "$run" "$dir" "$file" "$side")
      read -r ws wr < <(one "$velt" "$run" "$dir" "$file" "$side")
      echo "$side $cs $cr $ws $wr" >>"$W/$prog.rows"
    done
  done
  for side in base head; do
    col() { awk -v s="$side" -v c="$1" '$1 == s { print $c }' "$W/$prog.rows" | min; }
    echo "$prog $side cold-start=$(col 2) cold-reload=$(col 3) warm-start=$(col 4) warm-reload=$(col 5) (ms, best of $N)"
  done
done
