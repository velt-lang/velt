#!/usr/bin/env bash
# Debug build wall clock (link included) of two `velt`s, interleaved, best of N.
#
#   bench/build/link_rows.sh <base velt> <head velt> <work dir> <program.velt>...
#
# Each side builds every program once to fill its caches, then N rounds build it with base and
# head in turn, deleting the output and its stamps first, so each build compiles the program
# again and links it. Each side has a build cache of its own in the work dir: the machine-wide
# one holds what earlier builds left, and its index, which every build reads, can be much bigger
# for one `velt` than the other (30 million instructions more read it once). Set VELT_STD to the
# std both read (or leave each side to find its own), and VELT_PREBUILT_HOOKS alike on both
# sides. Prints one Markdown row per program: the best
# times in milliseconds of the whole command and of its link stage (`velt build -v`), the
# changes, and the output sizes. N defaults to 9.
#
# M5 step 2 (#2196: debug programs link velt_support's archive, not the shared runtime) used it
# on Linux, Windows (Git Bash) and macOS.
set -euo pipefail
[ $# -ge 4 ] || { sed -n '2,15p' "$0"; exit 2; }
BASE=$1 HEAD=$2 WORK=$3; shift 3
N=${N:-9}
mkdir -p "$WORK"
EXE=
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) EXE=.exe ;; esac
# perl, as macOS's date has no %N.
now_ms() { perl -MTime::HiRes=time -e 'printf "%d\n", time * 1000'; }
# The best of a list of numbers.
best_of() { sort -g | head -1; }
change() { awk -v b="$1" -v h="$2" 'BEGIN { printf "%+.1f%%", (h - b) * 100 / b }'; }
echo "| program | build, base ms | build, head ms | change | link, base ms | link, head ms | change | base bytes | head bytes |"
echo "|---|---:|---:|---:|---:|---:|---:|---:|---:|"
for src in "$@"; do
  name=$(basename "$(dirname "$src")")-$(basename "$src" .velt)
  for side in base head; do
    velt=$BASE; [ $side = head ] && velt=$HEAD
    : > "$WORK/$name.$side.wall"; : > "$WORK/$name.$side.link"
    VELT_BUILD_CACHE="$WORK/build-cache.$side" "$velt" build "$src" -o "$WORK/$name.$side$EXE" \
      > "$WORK/$name.$side.log" 2>&1 ||
      { echo "$side: velt build $src failed, see $WORK/$name.$side.log" >&2; exit 1; }
  done
  for _ in $(seq 1 "$N"); do
    for side in base head; do
      velt=$BASE; [ $side = head ] && velt=$HEAD
      out=$WORK/$name.$side$EXE
      rm -f "$out" "$out.link-stamp" "$out.build-stamp"
      t0=$(now_ms)
      VELT_BUILD_CACHE="$WORK/build-cache.$side" "$velt" build -v "$src" -o "$out" \
        > "$WORK/$name.$side.log" 2>&1 ||
        { echo "$side: $src failed, see $WORK/$name.$side.log" >&2; exit 1; }
      echo $(( $(now_ms) - t0 )) >> "$WORK/$name.$side.wall"
      sed -n 's/^velt: link *\([0-9.]*\) ms.*/\1/p' "$WORK/$name.$side.log" >> "$WORK/$name.$side.link"
    done
  done
  bw=$(best_of < "$WORK/$name.base.wall") hw=$(best_of < "$WORK/$name.head.wall")
  bl=$(best_of < "$WORK/$name.base.link") hl=$(best_of < "$WORK/$name.head.link")
  bs=$(( $(wc -c < "$WORK/$name.base$EXE") )) hs=$(( $(wc -c < "$WORK/$name.head$EXE") ))
  echo "| $name | $bw | $hw | $(change "$bw" "$hw") | $bl | $hl | $(change "$bl" "$hl") | $bs | $hs |"
done
echo
echo "Best of $N interleaved runs of \`velt build -v\` (debug): the wall clock of the whole command and"
echo "the \`link\` stage it reports."
