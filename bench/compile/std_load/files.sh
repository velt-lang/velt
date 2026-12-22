#!/usr/bin/env bash
# Which std files `velt check` of a program reads, and their lines, per module (the first two
# path parts under std/): what std's loading parses before the check (#5249). Linux only (an
# LD_PRELOAD shim, openlog.c, logs every .velt path a process opens).
#
#   files.sh VELT STD DIR
#
# DIR holds the program's main.velt. Runs with a fresh VELT_HOME and the build cache off.
set -euo pipefail
VELT=$1 STD=$(cd "$2" && pwd) DIR=$3
HERE=$(cd "$(dirname "$0")" && pwd)
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
cc -O1 -shared -fPIC -o "$W/openlog.so" "$HERE/openlog.c" -ldl
: > "$W/opened"
(cd "$DIR" && VELT_HOME=$W/home VELT_STD=$STD VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off \
  OPENLOG=$W/opened LD_PRELOAD=$W/openlog.so "$VELT" check main.velt > "$W/out" 2>&1) || {
  cat "$W/out"
  exit 1
}
grep -E "^$STD/" "$W/opened" | sort -u | while read -r f; do
  echo "$(wc -l < "$f") ${f#"$STD"/}"
done > "$W/lines"
echo "$(wc -l < "$W/lines") files, $(awk '{s+=$1} END {print s}' "$W/lines") lines"
echo "module lines files"
awk '{n=split($2,p,"/"); k=(n>2)?p[1]"/"p[2]:p[1]; s[k]+=$1; c[k]++}
  END {for (k in s) printf "%-34s %6d %4d\n", k, s[k], c[k]}' "$W/lines" | sort -k2 -n -r
