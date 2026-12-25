#!/usr/bin/env bash
# Blocks left by goldens that catch panics (#2818, #2979): each golden built in debug and with
# `--release`, then run $N times (default 20) per worker count (1 and 4) with the debug runtime's
# counters; prints the block counts seen (`blocks=A/F`, A allocated and F freed: equal when
# nothing leaks), the exit codes, and whether the last output matched the golden's `.out`.
#
#   bench/leak_rows.sh <velt> <std dir> <checkout> <golden>...   (golden: e.g. lang/catch_panic_drops_state)
#
# $OUT is the work directory (default a new temporary one).
set -uo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/pinned_zig.sh"
velt=$1 std=$2 tree=$3
shift 3
N=${N:-20}
OUT=${OUT:-$(mktemp -d)}
mkdir -p "$OUT"
export VELT_STD=$std
for g in "$@"; do
  n=$(basename "$g")
  for mode in debug release; do
    flag=
    [ $mode = release ] && flag=--release
    export VELT_HOME=$OUT/home-$mode
    "$velt" build $flag "$tree/tests/golden/$g.velt" -o "$OUT/$n-$mode" > "$OUT/$n-$mode.build" 2>&1 ||
      { echo "$g $mode: build failed (see $OUT/$n-$mode.build)"; continue; }
    exe=$OUT/$n-$mode
    [ -f "$exe.exe" ] && exe=$exe.exe
    for t in 1 4; do
      : > "$OUT/$n-$mode-$t.blocks"
      codes=""
      for _ in $(seq 1 "$N"); do
        VELT_THREADS=$t VELT_DEBUG_ALLOC=1 VELT_RC_STATS=1 timeout 120 "$exe" > "$OUT/$n-$mode-$t.out" 2> "$OUT/$n-$mode-$t.err"
        codes="$codes $?"
        grep -o 'blocks=[0-9]*/[0-9]*' "$OUT/$n-$mode-$t.err" | tail -1 >> "$OUT/$n-$mode-$t.blocks"
      done
      same=differs
      diff -q --strip-trailing-cr "$OUT/$n-$mode-$t.out" "$tree/tests/golden/$g.out" > /dev/null && same=same
      echo "$g $mode VELT_THREADS=$t: $(sort "$OUT/$n-$mode-$t.blocks" | uniq -c | tr -s ' \n' ' ')exits:$(echo $codes | tr ' ' '\n' | sort | uniq -c | tr -s ' \n' ' ')output $same"
    done
  done
done
