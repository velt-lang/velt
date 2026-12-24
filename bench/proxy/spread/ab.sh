#!/usr/bin/env bash
# The rows here (spreads of plain objects in programs with proxies or views, #4711) at two built
# trees, each with its release compiler and release runtime: instructions (cachegrind), then wall
# time, the best and the median of 15 interleaved runs of a 50 times longer loop, with a copy of the
# base's program for the noise.
#
#   bench/proxy/spread/ab.sh <base tree> <base velt> <head tree> <head velt> [<row>...]
set -eu
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
. "$here/../../pinned_zig.sh"
base=$1 base_velt=$2 head=$3 head_velt=$4
shift 4
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export VELT_THREADS=1

build() { # <side> <tree> <velt> <source> <out>
  VELT_HOME="$work/home_$1" VELT_STD="$2/std" "$3" build --release "$4" -o "$5" >"$work/log" 2>&1 ||
    { cat "$work/log" >&2; exit 1; }
  ! grep -E "debug build|can't be used" "$work/log" >&2 || exit 1
}

instr() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$1" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,
}

ms() {
  local s e
  s=$(date +%s%N)
  "$1" >/dev/null
  e=$(date +%s%N)
  echo $(((e - s) / 1000))
}

[ $# -gt 0 ] || set -- $(cd "$here" && ls ./*.velt | sed 's|^./||; s|\.velt$||')
printf '%-18s %12s %12s %8s   %s\n' row base head change "wall ms best/median: base, base again, head"
for r in "$@"; do
  sed -E 's/< 200000;/< 10000000;/; s/< 3000;/< 150000;/' "$here/$r.velt" >"$work/long.velt"
  build base "$base" "$base_velt" "$here/$r.velt" "$work/b"
  build head "$head" "$head_velt" "$here/$r.velt" "$work/h"
  build base "$base" "$base_velt" "$work/long.velt" "$work/lb"
  build head "$head" "$head_velt" "$work/long.velt" "$work/lh"
  cp "$work/lb" "$work/lc"
  [ "$("$work/lb")" = "$("$work/lh")" ] || { echo "$r: the outputs differ" >&2; exit 1; }
  for k in lb lc lh; do : >"$work/$k.t"; done
  for _ in $(seq 15); do
    for k in lb lc lh; do ms "$work/$k" >>"$work/$k.t"; done
  done
  b=$(instr "$work/b") h=$(instr "$work/h")
  wall=""
  for k in lb lc lh; do
    wall+=$(sort -n "$work/$k.t" | awk '{v[NR]=$1} END{printf "  %.1f/%.1f", v[1]/1000, v[8]/1000}')
  done
  printf '%-18s %12d %12d %+7.1f%% %s\n' "$r" "$b" "$h" \
    "$(awk "BEGIN{print ($h - $b) * 100 / $b}")" "$wall"
done
