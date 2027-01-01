#!/bin/bash
# Every program of a directory (bench/any_keys/shapes.mjs or forms.mjs writes them) run by a velt
# and by Node 22, three at a time: one line per program, SAME or the first line velt printed
# instead, then the count of those that are the same (#8399).
#
#   bench/any_keys/against_node.sh <dir of the velt to run> <programs dir> <result file>
#
# Each run has a home of its own, so no build of another compiler is taken, and makes no unit of
# std in the background (one helper of 350 MB for each home otherwise); set VELT_STD for a velt
# that cargo built into a target directory of another tree.
set -u
bin=${1:?the directory of the velt to run}
dir=${2:?the programs}
res=${3:?the result file}
one() {
  f=$1
  name=$(basename "$f" .velt)
  work=$dir/work/$name
  mkdir -p "$work/home"
  cp "$f" "$work/$name.mts"
  (
    cd "$work" || exit
    VELT_HOME=$work/home timeout 300 "$bin/velt" run "$f" > velt.out 2>&1
    echo "exit $?" >> velt.out
    timeout 60 node --experimental-transform-types --no-warnings "$name.mts" > node.out 2>&1
    echo "exit $?" >> node.out
  )
  if cmp -s "$work/velt.out" "$work/node.out"; then
    echo "$name SAME"
  else
    echo "$name DIFF: $(grep -v '^$' "$work/velt.out" | head -1 | sed "s|$dir/||" | cut -c1-150)"
  fi
}
export -f one
export bin dir VELT_CACHE_WARM=off
find "$dir" -maxdepth 1 -name '*.velt' | sort | xargs -P 3 -I{} bash -c 'one {}' | sort > "$res"
grep -c SAME "$res"
grep DIFF "$res"
