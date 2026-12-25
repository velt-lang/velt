#!/usr/bin/env bash
# Instructions (cachegrind) of release builds that link std's prebuilt hook objects, base against
# head: the objects import std's process statics (`STR_EPOCH`) as an `external global` reached
# through the GOT (velt_codegen_llvm `statics.rs`), which a static link relaxes to the word's
# address. Each side has its own `velt` and std, a build cache of its own that a first build fills
# with the hook objects (VELT_PREBUILT_HOOKS=fill), and a second build that links them; the row
# is that second program's instructions, and its output's head. Linux only (cachegrind).
#
#   static_import_rows.sh BASE_VELT BASE_TREE HEAD_VELT HEAD_TREE WORK [programs...]
#
# Programs default to the string and JSON rows below (paths under HEAD_TREE).
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
BASE_VELT=$1
BASE_TREE=$(cd "$2" && pwd)
HEAD_VELT=$3
HEAD_TREE=$(cd "$4" && pwd)
WORK=$5
shift 5
mkdir -p "$WORK"
WORK=$(cd "$WORK" && pwd)
export VELT_THREADS=1 VELT_BUILD_STAMP=off
rows=("$@")
if [ ${#rows[@]} -eq 0 ]; then
  rows=(
    bench/strings.velt
    bench/stdport/string_methods_long.velt
    bench/stdport/string_methods_wide.velt
    bench/json/stringify.velt
    bench/json/stringify_wide.velt
  )
  for f in "$HEAD_TREE"/bench/strings_utf16/*.velt; do
    rows+=("${f#"$HEAD_TREE"/}")
  done
fi
refs() {
  sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d , | head -1
}
for side in base head; do
  velt=$HEAD_VELT
  tree=$HEAD_TREE
  if [ "$side" = base ]; then
    velt=$BASE_VELT
    tree=$BASE_TREE
  fi
  cache=$WORK/cache-$side
  for r in "${rows[@]}"; do
    name=$(echo "${r#bench/}" | tr / _)
    name=${name%.velt}
    exe=$WORK/$name-$side
    env=(VELT_HOME="$WORK/home-$side" VELT_STD="$tree/std" VELT_BUILD_CACHE="$cache")
    env "${env[@]}" VELT_PREBUILT_HOOKS=fill "$velt" build --release "$HEAD_TREE/$r" -o "$exe" \
      >/dev/null 2>&1 || { printf '%s\t%s\tFAIL\n' "$name" "$side"; continue; }
    env "${env[@]}" VELT_STD_OBJECT_STATS=1 "$velt" build --release "$HEAD_TREE/$r" -o "$exe" \
      2>"$exe.stats" >/dev/null || { printf '%s\t%s\tFAIL\n' "$name" "$side"; continue; }
    found=$(grep -c 'object found' "$exe.stats" || true)
    out=$("$exe" 2>&1 | head -c 80 | tr '\n' ' ' || true)
    n=$(valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file="$exe.cg" "$exe" \
      2>&1 >/dev/null | refs)
    printf '%s\t%s\t%s\tobjects=%s\t%s\n' "$name" "$side" "$n" "$found" "$out"
  done
done
