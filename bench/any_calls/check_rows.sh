#!/usr/bin/env bash
# Rows next to bench/any_calls/ab.sh (run it first: this reuses its WORKDIR, trees, compilers
# and bench files): instructions (cachegrind, VELT_THREADS=1) of `velt build --release` of an
# app (APPDIR/main.velt, from `bench/compile/scale/app.py 10000 APPDIR`) and of `velt check` of
# the bench programs, and the VIR of REPRO (`--emit vir`, in WORKDIR/repro-<sha>.vir, with its
# diagnostics in .diag) at each ref, to compare with cmp.
#   bench/any_calls/check_rows.sh WORKDIR APPDIR REPRO SHA...
set -uo pipefail
W=$1 APP=$2 REPRO=$3
shift 3
count() {
  local s=$1
  shift
  (cd "$W/src-$s" && VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_STD="$W/src-$s/std" valgrind \
    --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    grep -oP 'I\s+refs:\s+\K[\d,]+' | tr -d ,)
}
for s in "$@"; do
  v="$W/target-$s/release/velt"
  b=$(mktemp -d "$W/rows-$s.XXXXXX")
  echo "$s build app10k $(count "$s" "$v" build --release "$APP/main.velt" -o "$b/app")"
  for p in any_call_caught call_loop sort_named any_sort; do
    echo "$s check $p $(count "$s" "$v" check "$W/bench/$p.velt")"
  done
  (cd "$W/src-$s" && VELT_STD="$W/src-$s/std" VELT_BUILD_CACHE=off "$v" build --release \
    --emit vir "$REPRO" > "$W/repro-$s.vir" 2> "$W/repro-$s.diag")
  echo "$s repro vir lines $(wc -l < "$W/repro-$s.vir") sortCaught $(grep -c sortCaught "$W/repro-$s.vir")"
done
