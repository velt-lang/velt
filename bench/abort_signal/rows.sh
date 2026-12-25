#!/usr/bin/env bash
# Instructions (cachegrind `I refs`) of the abort-signal micro benches in this directory, built
# with one compiler against two checkouts' std (std is read at compile time), base and head
# interleaved: live.velt (signals made, combined and dropped, no reason read) and reasons.velt
# (signals aborted and their reasons read).
# Usage: bench/abort_signal/rows.sh <velt> <base checkout> <head checkout> [runs]
# Needs valgrind. Use a release velt with its release runtime (`cargo build --release -p veltc
# -p velt_support`).
set -uo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"

HERE="$(cd "$(dirname "$0")" && pwd)"
VELT=$1 BASE=$2 HEAD=$3 RUNS=${4:-1}
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

for b in live reasons; do
  for side in base head; do
    dir=$BASE
    [ $side = head ] && dir=$HEAD
    VELT_HOME="$WORK/home-$b-$side" VELT_STD="$dir/std" "$VELT" build --release "$HERE/$b.velt" \
      -o "$WORK/$b-$side" >"$WORK/build" 2>&1 || { cat "$WORK/build"; exit 1; }
  done
  for r in $(seq "$RUNS"); do
    for side in base head; do
      valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
        "$WORK/$b-$side" >/dev/null 2>"$WORK/cg"
      n=$(grep -a 'I *refs' "$WORK/cg" | awk '{print $NF}' | tr -d ,)
      echo "$b run$r $side $n"
      eval "last_$side=$n"
    done
    awk -v b="$last_base" -v h="$last_head" -v n="$b" \
      'BEGIN { printf "%s run: head %+.1f%%\n", n, (h - b) * 100 / b }'
  done
done
