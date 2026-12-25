#!/usr/bin/env bash
# Instructions (cachegrind, one thread) of the --release programs of read_keep/: 20,000 `read`s
# of an `RwLock` whose callbacks take elements out of the caller's arrays (r1-r5) or keep
# closures in the caller's containers (r9-r12c: over numbers, a caller's interface value with a
# lock-set implementation, one without, a caller's class object), the rows of #3126's read-mode
# routing (#4056). Linux only (valgrind).
#
#   bench/compile/read_keep_instr.sh BASE_TREE BASE_VELT HEAD_TREE HEAD_VELT [WORK]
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
for f in "$here"/read_keep/*.velt; do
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
