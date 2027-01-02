#!/bin/bash
# Bytes of the executables two velts build of each program of a list, debug and release: does a
# program that gives no object a new key through `any` stay as it was (#8399)?
#
#   bench/any_keys/sizes.sh <dir of the base velt> <dir of the head velt> <work dir> < list
#
# The list names programs from the root of the repository, one a line. Both velts read the std of
# this tree ($VELT_STD, else ./std): for a change of the compiler only.
set -u
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
base=${1:?the directory of the base velt}
head=${2:?the directory of the head velt}
out=${3:?work dir}
root=$(git rev-parse --show-toplevel)
export VELT_STD=${VELT_STD:-$root/std}
mkdir -p "$out"
# (No unit of std made in the background for each fresh home.)
export VELT_CACHE_WARM=off
printf "%-56s %12s %12s %8s\n" program base head diff
while read -r f; do
  [ -z "$f" ] && continue
  name=$(echo "$f" | tr '/.' '__')
  for mode in debug release; do
    flag=""
    [ "$mode" = release ] && flag="--release"
    for side in base head; do
      bin=$base
      [ $side = head ] && bin=$head
      mkdir -p "$out/home-$side"
      (cd "$(dirname "$root/$f")" && VELT_HOME=$out/home-$side timeout 600 "$bin/velt" build $flag "$root/$f" \
        -o "$out/$name.$mode.$side" > "$out/$name.$mode.$side.log" 2>&1)
    done
    b=$(stat -c %s "$out/$name.$mode.base" 2> /dev/null || echo 0)
    h=$(stat -c %s "$out/$name.$mode.head" 2> /dev/null || echo 0)
    printf "%-56s %12s %12s %8s\n" "$f ($mode)" "$b" "$h" "$((h - b))"
  done
done
