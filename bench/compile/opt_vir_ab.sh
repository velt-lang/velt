#!/usr/bin/env bash
# The release VIR of a set of programs from two compilers, compared, and the instructions each
# compiler retires on them summed (#4182: a change to velt_opt that must keep its output).
#
#   opt_vir_ab.sh BASE_VELT HEAD_VELT STD [LIST]
#
# LIST holds one program per line, relative to the repository (default: opt_vir_ab.list beside
# this script). Every program must build with both compilers and give the same VIR: the script
# exits 1 when one differs or does not build, or when fewer programs were compared than LIST
# holds. Instructions are velt's own: `/usr/bin/time -l` on macOS, `perf stat -e instructions:u`
# on Linux (children are not counted); without `perf` they are not measured.
set -uo pipefail
BASE=$1
HEAD=$2
export VELT_STD=$3 VELT_BUILD_CACHE=off
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
LIST=${4:-$HERE/opt_vir_ab.list}
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
if [ "$(uname)" = Darwin ]; then
  COUNT=time
elif command -v perf >/dev/null && [[ $(perf stat -x, -e instructions:u true 2>&1 >/dev/null | awk -F, '/instructions/ {print $1}') =~ ^[0-9]+$ ]]; then
  COUNT=perf
else
  COUNT=none
fi
# Build program $2 with compiler $1, its VIR to $3; prints the instructions retired (empty when
# not measured).
build() {
  local n
  n=$(count "$@")
  case $n in '' | *[!0-9]*) n= ;; esac
  echo "$n"
}

# The build itself; prints the count as the counter wrote it.
count() {
  case $COUNT in
    time)
      /usr/bin/time -l "$1" build --release --emit vir "$ROOT/$2" >"$3" 2>"$W/err"
      awk '/instructions retired/ {print $1}' "$W/err" | head -1
      ;;
    perf)
      perf stat -x, -e instructions:u -o "$W/perf" "$1" build --release --emit vir "$ROOT/$2" >"$3" 2>"$W/err"
      awk -F, '/instructions/ {print $1}' "$W/perf" | head -1
      ;;
    *) "$1" build --release --emit vir "$ROOT/$2" >"$3" 2>"$W/err" ;;
  esac
}
listed=$(grep -c . "$LIST")
sb=0 sh=0 n=0 d=0 failed=0
while read -r f; do
  [ -n "$f" ] || continue
  b=$(build "$BASE" "$f" "$W/base.vir")
  h=$(build "$HEAD" "$f" "$W/head.vir")
  if [ ! -s "$W/base.vir" ] || [ ! -s "$W/head.vir" ]; then
    failed=$((failed + 1))
    echo "does not build: $f"
    continue
  fi
  n=$((n + 1))
  cmp -s "$W/base.vir" "$W/head.vir" || { d=$((d + 1)); echo "differs: $f"; }
  sb=$((sb + ${b:-0})) sh=$((sh + ${h:-0}))
done <"$LIST"
if [ "$sb" -gt 0 ]; then
  counted="instructions base $sb, head $sh ($(echo "scale=2; 100 * ($sh - $sb) / $sb" | bc)%)"
else
  counted="instructions not measured"
fi
echo "programs $n of $listed, VIR differs in $d, $failed do not build; $counted"
[ "$d" -eq 0 ] && [ "$failed" -eq 0 ] && [ "$n" -eq "$listed" ]
