#!/usr/bin/env bash
# CPU seconds of the goldens of LIST built as the golden harness builds them (#4182): each golden
# in debug, then `--release`, one after the other, all against one build cache (the harness's
# case: one cache per checkout), which starts empty. Children (clang, the linker) included.
# Extra environment for every build is passed through (e.g. VELT_PREBUILT_HOOKS=fill).
#
#   cpu.sh VELT REPO LIST OUT
#
# Writes OUT/cpu.tsv: golden, debug s, release s; prints the totals.
set -uo pipefail
VELT=$1
REPO=$2
LIST=$3
OUT=$4
mkdir -p "$OUT/work"
export VELT_STD=$REPO/std
export VELT_BUILD_CACHE=$OUT/cache
: >"$OUT/cpu.tsv"
TIMEFORMAT='%U %S'
while read -r g; do
  row=$g
  for flags in "" "--release"; do
    rm -rf "$OUT/work/out"*
    # shellcheck disable=SC2086
    { time (cd "$OUT/work" && "$VELT" build $flags "$REPO/tests/golden/$g" -o "$OUT/work/out" \
      >/dev/null 2>&1); } 2>"$OUT/t"
    row="$row\t$(awk '{print $1 + $2}' "$OUT/t")"
  done
  echo -e "$row" >>"$OUT/cpu.tsv"
done <"$LIST"
awk -F'\t' '{d += $2; r += $3} END {printf "debug %.1f s, release %.1f s, both %.1f s\n", d, r, d + r}' "$OUT/cpu.tsv"
