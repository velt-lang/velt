#!/usr/bin/env bash
# What the JSON readers and writers generated per type cost the compiler, with the std of BASE_STD
# and of HEAD_STD (std is read at compile time, so one release `velt` builds both): for each
# program the generated JSON lines (VELT_EMIT_GENERATED), and the instructions (callgrind) of
# `velt check` and of `velt build` (debug), the compiler process only. Each side, program and mode
# has a build cache of its own, warmed by runs that are not counted: a check of the program (the
# generators' host), and for a debug build one of tests/golden/m1/hello.velt (std's own objects),
# not of the program, whose finished build the cache would hand back.
# With "auto" for HEAD_STD, this tree's. Linux only (valgrind).
#
#   bench/json/generated_ab.sh VELT BASE_STD HEAD_STD|auto WORKDIR PROGRAM.velt...
#
# A program is checked from the nearest directory above it with a package.velt, else its own.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
VELT=$(realpath "$1")
BASE=$2
HEAD=$3
[ "$HEAD" = auto ] && HEAD=$ROOT/std
mkdir -p "$4"
WORK=$(cd "$4" && pwd)
shift 4
export VELT_THREADS=1
rm -rf "${WORK:?}/base" "${WORK:?}/head"
mkdir -p "$WORK/base" "$WORK/head"
# Paths of one length, so that what holds a path is as long on both sides.
cp -r "$BASE" "$WORK/base/std"
cp -r "$HEAD" "$WORK/head/std"

# package <file>: the directory a program is checked from.
package() {
  local d
  d=$(dirname "$1")
  while [ "$d" != / ] && [ ! -f "$d/package.velt" ]; do d=$(dirname "$d"); done
  if [ "$d" = / ]; then dirname "$1"; else echo "$d"; fi
}

# row <side> <mode> <file>: one count, printed as `<program>\t<mode>\t<side>\t<n>`.
row() {
  local side=$1 mode=$2 file=$3 name own n
  name=$(basename "$(package "$file")")/$(basename "$file")
  own=$WORK/$side/$mode-$(echo "$file" | tr / _)
  mkdir -p "$own/generated"
  export VELT_STD=$WORK/$side/std VELT_HOME=$own/home VELT_BUILD_CACHE=$own/cache
  local cmd=("$VELT" check "$file")
  [ "$mode" = debug ] && cmd=("$VELT" build "$file" -o "$own/out")
  cd "$(package "$file")"
  trap 'echo "$name $mode $side failed:" >&2; tail -5 "$own/log" >&2' ERR
  VELT_EMIT_GENERATED=$own/generated "$VELT" check "$file" >"$own/log" 2>&1
  if [ "$mode" = check ]; then
    n=$(find "$own/generated" -path '*encoding/json*' -name '*.velt' -exec cat {} + | wc -l)
    printf '%s\tlines\t%s\t%s\n' "$name" "$side" "$n"
    "${cmd[@]}" >"$own/log" 2>&1
  else
    "$VELT" build "$ROOT/tests/golden/m1/hello.velt" -o "$own/hello" >"$own/log" 2>&1
  fi
  n=$(valgrind --tool=callgrind --callgrind-out-file="$own/callgrind" "${cmd[@]}" 2>&1 >/dev/null |
    sed -n 's/.*Collected : \([0-9]*\).*/\1/p' | head -1)
  printf '%s\t%s\t%s\t%s\n' "$name" "$mode" "$side" "$n"
}

for f in "$@"; do
  file=$(realpath "$f")
  for mode in check debug; do
    row base "$mode" "$file" &
    row head "$mode" "$file" &
  done
  wait # four at a time
done | sort | awk -F'\t' '
  $3 == "base" { base[$1 $2] = $4 }
  $3 == "head" { b = base[$1 $2]; printf "%-24s %-6s %14d %14d %+.2f%%\n", $1, $2, b, $4, ($4 - b) * 100 / b }'
