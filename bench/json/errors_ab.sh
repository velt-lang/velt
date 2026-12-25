#!/usr/bin/env bash
# Instructions (cachegrind) of bench/json's typed parses, of good text and of text that is refused
# (parse_refused.velt, a row each), with the std of BASE_STD and of this tree, built by one release
# `velt` (std is read at compile time) with `--release`, no build cache; then the size of each
# binary. Prints `<row> <base> <head> <change>`, and fails when the two print different text.
# Linux only (valgrind).
#
#   bench/json/errors_ab.sh VELT BASE_STD WORKDIR
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
VELT=$1
BASE=$2
WORK=$3
mkdir -p "$WORK"
export VELT_BUILD_CACHE=off VELT_THREADS=1

# line <row> <base> <head>
line() {
  awk -v r="$1" -v a="$2" -v b="$3" 'BEGIN { printf "%-28s %13d %13d %+.2f%%\n", r, a, b, (b - a) * 100 / a }'
}
# count <side> <program> [row]: its instructions, in a file; its output in another.
count() {
  local side=$1 program=$2 out
  shift 2
  out=$WORK/$program-${1:-all}-$side
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$WORK/$program-$side" "$@" \
    2>"$out.log" >"$out.out"
  sed -n 's/.*I *refs: *\([0-9,]*\).*/\1/p' "$out.log" | tr -d , >"$out.n"
}
# build <program> <side>
build() {
  local std=$ROOT/std log=$WORK/$1-$2.log
  [ "$2" = base ] && std=$BASE
  VELT_STD=$std "$VELT" build --release "$ROOT/bench/json/$1.velt" -o "$WORK/$1-$2" >"$log" 2>&1 ||
    { tail -20 "$log" >&2; return 1; }
  ! grep -E "pinned zig|debug build of the runtime" "$log" >&2
}
export -f count build
export ROOT VELT BASE WORK
JOBS=$(nproc)
programs=(parse_refused parse_typed parse_object parse_union parse_stringify optional_fields)
rows=("parse_refused deep" "parse_refused flat" "parse_refused shape"
  parse_typed parse_object parse_union parse_stringify
  "optional_fields round" "optional_fields absent" "optional_fields reversed"
  "optional_fields one_absent" "optional_fields present" "optional_fields integers")
printf '%s\n' "${programs[@]}" | xargs -P "$JOBS" -I{} bash -euc 'build {} base; build {} head'
# Instruction counts don't depend on what else runs, so the rows are counted side by side.
printf 'base %s\nhead %s\n' $(printf '%s\n' "${rows[@]}" | sed 'p' | tr ' ' '~') | tr '~' ' ' |
  xargs -P "$JOBS" -I{} bash -euc 'count {}'
for r in "${rows[@]}"; do
  read -r program row <<<"$r"
  out=$WORK/$program-${row:-all}
  cmp "$out-base.out" "$out-head.out"
  line "$r" "$(cat "$out-base.n")" "$(cat "$out-head.n")"
done
for p in "${programs[@]}"; do
  line "bytes of $p" "$(stat -c %s "$WORK/$p-base")" "$(stat -c %s "$WORK/$p-head")"
done
