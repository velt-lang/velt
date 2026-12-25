#!/usr/bin/env bash
# Cleanup pads (#2979): what a compiler change to them costs, base against head, on this machine.
#
#   bench/unwind_pads_ab.sh <base velt> <head velt> <std dir> <program>...
#
# For each program, both compilers build it with `--release` from one and the same path, reading
# one std (<std dir>: panic locations hold std's paths, so two std copies would differ), and the
# script prints:
#   - whether their LLVM IR is the same (`--emit=llvm`), and how many cleanup pads the head's has
#     (`landingpad` on Linux and macOS, `cleanuppad` funclets on Windows);
#   - the executables' sizes, and the best of $N runs of each (default 9), base and head
#     interleaved; on a busy machine a wall-clock row moves by several percent with no change, so
#     read the times next to a program whose IR is the same.
# $OUT is the work directory (default a new temporary one). MODE=debug builds debug programs
# (Cranelift) instead: no IR to compare, and the pads row counts nothing. HEAD_STD gives the head
# a std of its own (a change to std as well), at the price of differing panic locations.
set -uo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/pinned_zig.sh"
base=$1 head=$2 std=$3
shift 3
N=${N:-9}
OUT=${OUT:-$(mktemp -d)}
mkdir -p "$OUT"
export VELT_PREBUILT_HOOKS=0
release=--release
[ "${MODE:-release}" = debug ] && release=
exe=""
case "$(uname -s)" in MINGW* | MSYS* | CYGWIN*) exe=.exe ;; esac
ms() { date +%s%N | awk '{ printf "%d", $1 / 1000000 }'; }
for p in "$@"; do
  n=$(basename "$p" .velt)
  for side in base head; do
    velt=$base VELT_STD=$std
    [ $side = head ] && velt=$head VELT_STD=${HEAD_STD:-$std}
    export VELT_HOME=$OUT/home-$side VELT_STD
    : > "$OUT/$n-$side.ll"
    [ -n "$release" ] &&
      "$velt" build --release --emit=llvm "$p" > "$OUT/$n-$side.ll" 2> "$OUT/$n-$side.log"
    "$velt" build $release "$p" -o "$OUT/$n-$side$exe" >> "$OUT/$n-$side.log" 2>&1 ||
      { echo "$n: $side build failed (see $OUT/$n-$side.log)"; continue 2; }
  done
  pads=$(grep -cE "landingpad|cleanuppad within none" "$OUT/$n-head.ll")
  ir=differs
  cmp -s "$OUT/$n-base.ll" "$OUT/$n-head.ll" && ir=same
  [ -z "$release" ] && ir=n/a
  best_base=999999999 best_head=999999999
  for _ in $(seq 1 "$N"); do
    for side in base head; do
      t0=$(ms)
      "$OUT/$n-$side$exe" > /dev/null 2>&1
      t=$(($(ms) - t0))
      if [ $side = base ]; then
        [ $t -lt $best_base ] && best_base=$t
      else
        [ $t -lt $best_head ] && best_head=$t
      fi
    done
  done
  size_base=$(wc -c < "$OUT/$n-base$exe") size_head=$(wc -c < "$OUT/$n-head$exe")
  awk -v n="$n" -v ir="$ir" -v pads="$pads" -v bt="$best_base" -v ht="$best_head" \
    -v bs="$size_base" -v hs="$size_head" 'BEGIN {
      printf "%s: IR %s, %d pads at head; best %d -> %d ms (%+.1f%%); exe %d -> %d bytes (%+.2f%%)\n",
        n, ir, pads, bt, ht, (ht - bt) * 100 / bt, bs, hs, (hs - bs) * 100 / bs }'
done
