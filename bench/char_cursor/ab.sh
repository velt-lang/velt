#!/bin/bash
# Instructions (cachegrind, VELT_THREADS=1) of programs built by two release compilers, each with
# its own std and a fresh VELT_HOME, and whether their outputs match.
#
#   bench/char_cursor/ab.sh <base velt> <base std> <head velt> <head std> <work dir> <prog.velt>...
#
# Each velt binary needs its release runtime beside it (`cargo build --release -p velt_support`);
# a build that links a debug runtime is flagged. The rows of #5228's charCodeAt items:
#   bench/char_cursor/ab.sh ... bench/char_cursor/scan.velt bench/char_cursor/scan_param.velt \
#     bench/char_cursor/scan_wide.velt bench/strings.velt bench/stdport/url_parse.velt
set -u
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
if [ $# -lt 6 ]; then
  sed -n '2,10p' "$0"
  exit 2
fi
declare -A VELT=([base]=$1 [head]=$3)
declare -A STD=([base]=$2 [head]=$4)
D=$5
shift 5
mkdir -p "$D"
for p in "$@"; do
  n=$(basename "$p" .velt)
  line="$n:"
  for s in base head; do
    H=$D/home-$s-$n
    mkdir -p "$H"
    : > "$D/$n.$s.out"
    if ! VELT_STD=${STD[$s]} VELT_HOME=$H timeout 900 "${VELT[$s]}" build --release "$p" -o "$D/$n.$s" > "$D/$n.$s.build" 2>&1; then
      line="$line $s build failed ($(grep -m1 -i error "$D/$n.$s.build"))"
      continue
    fi
    grep -q 'debug build of the runtime' "$D/$n.$s.build" && line="$line [$s: DEBUG RUNTIME]"
    (cd "$D" && VELT_THREADS=1 setsid timeout 900 valgrind --tool=cachegrind --cache-sim=no \
      --cachegrind-out-file=/dev/null "./$n.$s" > "$n.$s.out" 2> "$n.$s.vg" < /dev/null)
    line="$line $s $(grep -E 'I *refs' "$D/$n.$s.vg" | sed 's/.*refs: *//')"
  done
  if cmp -s "$D/$n.base.out" "$D/$n.head.out"; then
    line="$line (same output)"
  else
    line="$line (OUTPUT DIFFERS)"
  fi
  echo "$line"
done
