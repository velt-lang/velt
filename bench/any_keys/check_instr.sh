#!/bin/bash
# Instructions (cachegrind, no cache simulation) of `velt check` of each program of a list with two
# velts, one thread, a fresh home for every run (#8399).
#
#   bench/any_keys/check_instr.sh <dir of the base velt> <dir of the head velt> <work dir> < list
#
# The list names programs from the root of the repository, one a line. Both velts read the std of
# this tree ($VELT_STD, else ./std): for a change of the compiler only. Needs valgrind.
set -u
base=${1:?the directory of the base velt}
head=${2:?the directory of the head velt}
out=${3:?work dir}
root=$(git rev-parse --show-toplevel)
export VELT_STD=${VELT_STD:-$root/std} VELT_THREADS=1
mkdir -p "$out"
# (No unit of std made in the background for each fresh home.)
export VELT_CACHE_WARM=off
instr() { # <dir of a velt> <program>
  home=$(mktemp -d "$out/home.XXXXXX")
  (cd "$(dirname "$root/$2")" && VELT_HOME=$home valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "$1/velt" check "$root/$2" 2>&1 > /dev/null |
    sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,)
}
printf "%-50s %16s %16s %9s\n" program base head change
while read -r f; do
  [ -z "$f" ] && continue
  b=$(instr "$base" "$f")
  h=$(instr "$head" "$f")
  printf "%-50s %16s %16s %8s%%\n" "$f" "$b" "$h" "$(awk -v b="$b" -v h="$h" 'BEGIN { printf "%+.3f", (h - b) * 100 / b }')"
done
