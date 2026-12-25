#!/usr/bin/env bash
# Instructions (cachegrind, one thread) of the --release programs of using_keeps_this/: a million
# `using`s of objects whose `[Symbol.dispose]()` hook keeps `this` in a pool (a class alone, and a
# class with a subclass overriding the hook, taken back last-in first-out or first-in first-out),
# and of hooks that keep nothing (using_loop) or only call a method of `this` that keeps nothing
# (borrow_close), the rows of #4085 item 3 (#4115). Linux only
# (valgrind).
#
#   bench/compile/using_keeps_this_instr.sh BASE_TREE BASE_VELT HEAD_TREE HEAD_VELT [WORK]
#
# Each side builds with its own release `velt` and reads its own std. Prints
# `<row> base=<n> head=<n> <change>`, after checking both programs print the same.
set -uo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
bt=$(cd "$1" && pwd) bv=$2 ht=$(cd "$3" && pwd) hv=$4
w=${5:-$(mktemp -d)}
mkdir -p "$w"
here=$(cd "$(dirname "$0")" && pwd)
count() {
  VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" \
    2>&1 >/dev/null | sed -n 's/.*I *refs: *//p' | tr -d ,
}
for f in "$here"/using_keeps_this/*.velt; do
  n=$(basename "$f" .velt)
  for side in base head; do
    if [ $side = base ]; then t=$bt v=$bv; else t=$ht v=$hv; fi
    VELT_STD="$t/std" VELT_BUILD_CACHE=off VELT_HOME="$w/home-$side" \
      "$v" build --release "$f" -o "$w/$side-$n" > /dev/null 2>&1 || echo "$n: $side build failed"
  done
  if ! cmp -s <("$w/base-$n") <("$w/head-$n"); then
    echo "$n: the two programs print different output"
  fi
  b=$(count "$w/base-$n") h=$(count "$w/head-$n")
  awk -v n="$n" -v b="$b" -v h="$h" 'BEGIN { printf "%s base=%s head=%s %+.2f%%\n", n, b, h, (h - b) * 100 / b }'
done
