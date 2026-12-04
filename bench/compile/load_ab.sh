#!/usr/bin/env bash
# The release LLVM IR of a set of programs from two compilers, compared, and the fewest
# instructions each compiler retires on each program over RUNS builds, summed (#4182: a change to
# how programs load must keep the output). The build cache is on, as users have it, and warmed
# for each compiler first: std's parses come from it, so loading is what is left of the parse.
#
#   load_ab.sh BASE_VELT HEAD_VELT STD LIST [RUNS]
#
# LIST holds one program per line, relative to the repository. Every program must build with both
# compilers and give the same IR: the script exits 1 when one differs or does not build, or when
# fewer programs were compared than LIST holds. Instructions are velt's own: `/usr/bin/time -l`
# on macOS, `perf stat -e instructions:u` on Linux (children are not counted); without `perf`
# they are not measured. clang does not run (`--emit llvm`).
set -uo pipefail
BASE=$1
HEAD=$2
export VELT_STD=$3
LIST=$4
RUNS=${5:-3}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
export VELT_BUILD_CACHE=$W/cache
if [ "$(uname)" = Darwin ]; then
  COUNT=time
elif command -v perf >/dev/null && [[ $(perf stat -x, -e instructions:u true 2>&1 >/dev/null | awk -F, '/instructions/ {print $1}') =~ ^[0-9]+$ ]]; then
  COUNT=perf
else
  COUNT=none
fi
# Build program $2 with compiler $1, its IR to $3; prints the instructions retired (empty when not
# measured).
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
      /usr/bin/time -l "$1" build --release --emit llvm "$ROOT/$2" >"$3" 2>"$W/err"
      awk '/instructions retired/ {print $1}' "$W/err" | head -1
      ;;
    perf)
      perf stat -x, -e instructions:u -o "$W/perf" "$1" build --release --emit llvm "$ROOT/$2" >"$3" 2>"$W/err"
      awk -F, '/instructions/ {print $1}' "$W/perf" | head -1
      ;;
    *) "$1" build --release --emit llvm "$ROOT/$2" >"$3" 2>"$W/err" ;;
  esac
}
# The fewest instructions of RUNS builds of program $2 by compiler $1 (0 when not measured); the
# IR goes to $3.
best() {
  local min=0 i n
  for ((i = 0; i < RUNS; i++)); do
    n=$(build "$1" "$2" "$3")
    n=${n:-0}
    if [ "$min" = 0 ] || [ "$n" -lt "$min" ]; then min=$n; fi
  done
  echo "$min"
}
first=$(head -1 "$LIST")
build "$BASE" "$first" /dev/null >/dev/null
build "$HEAD" "$first" /dev/null >/dev/null
listed=$(grep -c . "$LIST")
sb=0 sh=0 n=0 d=0 failed=0
while read -r f; do
  [ -n "$f" ] || continue
  b=$(best "$BASE" "$f" "$W/base.ll")
  h=$(best "$HEAD" "$f" "$W/head.ll")
  if [ ! -s "$W/base.ll" ] || [ ! -s "$W/head.ll" ]; then
    failed=$((failed + 1))
    echo "does not build: $f"
    continue
  fi
  n=$((n + 1))
  cmp -s "$W/base.ll" "$W/head.ll" || { d=$((d + 1)); echo "differs: $f"; }
  sb=$((sb + b)) sh=$((sh + h))
done <"$LIST"
if [ "$sb" -gt 0 ]; then
  counted="instructions base $sb, head $sh ($(echo "scale=2; 100 * ($sh - $sb) / $sb" | bc)%)"
else
  counted="instructions not measured"
fi
echo "programs $n of $listed, IR differs in $d, $failed do not build; $counted"
[ "$d" -eq 0 ] && [ "$failed" -eq 0 ] && [ "$n" -eq "$listed" ]
