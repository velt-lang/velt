#!/usr/bin/env bash
# What a golden's build costs (#4182): for each golden of LIST (paths below tests/golden), `velt
# build` in debug and `--release`, as the golden harness builds them, with:
#   - velt's own instructions (cachegrind, `--cache-sim=no`; the clang and linker children are
#     not counted), and
#   - `--timings`' stages (velt's own lines on stderr), and the CPU seconds of the whole build,
#     children included.
# Each build gets a build cache of its own, as cold as a shard's first build (CACHE=cold), or the
# one cache the run shares (CACHE=shared, the harness's case: one cache per checkout).
#
#   measure.sh VELT REPO LIST OUT [JOBS=4]
#
# Writes OUT/<mode>.tsv: golden, instructions, user+sys CPU seconds, and OUT/timings/<golden>.<mode>.
set -uo pipefail
VELT=$1
REPO=$2
LIST=$3
OUT=$4
JOBS=${5:-4}
CACHE=${CACHE:-cold}
mkdir -p "$OUT/timings" "$OUT/work"
export VELT_STD=$REPO/std
one() { # $1: golden (relative), $2: mode (debug|release)
  local g=$1 mode=$2 name w flags=() ir cpu
  name=$(echo "$g" | tr '/' '_')
  w=$OUT/work/$name.$mode
  rm -rf "$w"
  mkdir -p "$w"
  [ "$mode" = release ] && flags=(--release)
  local cache=$w/cache
  [ "$CACHE" = shared ] && cache=$OUT/shared-cache
  # Instructions: velt alone.
  ir=$(cd "$w" && VELT_BUILD_CACHE=$cache valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "$VELT" build "${flags[@]}" "$REPO/tests/golden/$g" -o "$w/a.out" \
    2>&1 >/dev/null | sed -n 's/.*I *refs: *//p' | tr -d ,)
  # Stages and CPU seconds, from a second build with a cache as cold as the first's.
  rm -rf "$w/cache" "$w/a.out"
  # bash's `time` (no /usr/bin/time everywhere): user and system seconds, children included.
  local TIMEFORMAT='%U %S'
  { time (cd "$w" && VELT_BUILD_CACHE=$cache "$VELT" build "${flags[@]}" --timings \
    "$REPO/tests/golden/$g" -o "$w/a.out" >/dev/null 2>"$OUT/timings/$name.$mode"); } 2>"$w/cpu"
  cpu=$(awk '{print $1 + $2}' "$w/cpu")
  echo -e "$g\t$ir\t$cpu" >>"$OUT/$mode.tsv"
  rm -rf "$w"
}
export -f one
export VELT REPO OUT CACHE
: >"$OUT/debug.tsv"
: >"$OUT/release.tsv"
for mode in debug release; do
  xargs -P "$JOBS" -I{} bash -c "one {} $mode" <"$LIST"
done
for mode in debug release; do
  sort -o "$OUT/$mode.tsv" "$OUT/$mode.tsv"
  awk -F'\t' -v m="$mode" '{ir += $2; cpu += $3; n++} END {printf "%s: %d goldens, %.2f G instructions, %.1f CPU s\n", m, n, ir / 1e9, cpu}' "$OUT/$mode.tsv"
done
