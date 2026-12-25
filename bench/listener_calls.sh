#!/usr/bin/env bash
# Instructions (cachegrind) and wall time (best and median of RUNS, 15 unless set, the sides taking
# turns) of listeners.velt and listeners_writer.velt built by two release compilers:
#
#   bench/listener_calls.sh BASE_TREE BASE_TARGET HEAD_TREE HEAD_TARGET WORK_DIR
#
# A tree is a checkout (its std is used), a target its CARGO_TARGET_DIR. `again` is a copy of the
# base's program: how far it is from `base` is the machine's noise. Needs valgrind and GNU date.
set -euo pipefail
shopt -s inherit_errexit
if [ $# -ne 5 ]; then
  echo "usage: bench/listener_calls.sh BASE_TREE BASE_TARGET HEAD_TREE HEAD_TARGET WORK_DIR" >&2
  exit 2
fi
here=$(cd "$(dirname "$0")" && pwd)
base_tree=$1 base_target=$2 head_tree=$3 head_target=$4
mkdir -p "$5"
work=$(cd "$5" && pwd)
runs=${RUNS:-15}
export VELT_THREADS=1

build() { # <tree> <target> <name> <exe>
  VELT_STD="$1/std" VELT_SUPPORT_LIB="$2/release/libvelt_support.a" \
    "$2/release/velt" build --release --backend llvm "$here/$3.velt" -o "$4" > "$4.log" 2>&1 ||
    { cat "$4.log" >&2; exit 1; }
}

count() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$1" 2>&1 > /dev/null |
    sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,
}

for name in listeners listeners_writer; do
  build "$base_tree" "$base_target" "$name" "$work/$name.base"
  build "$head_tree" "$head_target" "$name" "$work/$name.head"
  cp "$work/$name.base" "$work/$name.again"
  "$work/$name.base" > "$work/base.out"
  "$work/$name.head" > "$work/head.out"
  cmp "$work/base.out" "$work/head.out"
  b=$(count "$work/$name.base")
  h=$(count "$work/$name.head")
  awk -v n="$name" -v b="$b" -v h="$h" \
    'BEGIN { printf "%s instructions base=%d head=%d change=%+.2f%%\n", n, b, h, (h - b) * 100 / b }'
  for side in base again head; do : > "$work/$side.ns"; done
  for ((i = 0; i < runs; i++)); do
    for side in base again head; do
      s=$(date +%s%N)
      "$work/$name.$side" > /dev/null
      e=$(date +%s%N)
      echo $((e - s)) >> "$work/$side.ns"
    done
  done
  for side in base again head; do
    sort -n "$work/$side.ns" | awk -v n="$name" -v s="$side" \
      '{ t[NR] = $1 / 1e6 } END { printf "%s %s best=%.1f ms median=%.1f ms\n", n, s, t[1], t[int((NR + 1) / 2)] }'
  done
done
