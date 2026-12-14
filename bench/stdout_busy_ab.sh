#!/usr/bin/env bash
# The write of output a busy worker holds back (#4988, std/lang/hooks/sched_output.velt), base std
# against head std with one `velt` (a std-only change: std is read at compile time), on Linux:
# instructions of the programs by cachegrind.
#
#   bench/stdout_busy_ab.sh VELT BASE_STD HEAD_STD [WORK]
#
# Rows, each `name threads base head change`, the programs built with `velt build --release`:
# - printing: bench/stdout_lines.velt (100,000 lines in one poll) and bench/stdout_yield_lines.velt
#   (50,000 lines, a yield after each), stdout to a file and to a pipe;
# - not printing during the run (the executor's polls and I/O looks only): bench/async's
#   root_yields, yield_timer, spawn_many and fanout_all.
# Each with VELT_THREADS=1 and =4; the 4-thread rows are the least of 3 runs (the threads'
# interleaving moves them). The bound is wall time (10 ms), and cachegrind runs a program some 50
# times slower, so the early writes come far more often under it than in a real run (and vary
# from run to run): the `-10s` rows give the printing programs' cost with the head std's bound
# raised to 10 s, where no early write comes: the cost of the checks alone. Needs valgrind and
# python3.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
V=${1:?velt}
BS=${2:?base std}
HS=${3:?head std}
W=${4:-$PWD/stdout-busy-ab}
mkdir -p "$W/cg"

PRINTING="stdout_lines stdout_yield_lines"
QUIET="async/root_yields async/yield_timer async/spawn_many async/fanout_all"

# instr <prefix>: the instructions cachegrind counted, over the files of one run.
instr() {
  python3 -I - "$@" <<'PY'
import glob, sys
total = 0
for path in glob.glob(sys.argv[1] + ".*"):
    for line in open(path):
        if line.startswith("summary:"):
            total += int(line.split()[1])
print(total)
PY
}

# run <out prefix> <threads> <sink: file|pipe> <program>: one run under cachegrind.
run() {
  local out=$1 threads=$2 sink=$3 prog=$4
  rm -f "$out".*
  if [[ $sink == pipe ]]; then
    VELT_THREADS=$threads valgrind --tool=cachegrind --cache-sim=no \
      --cachegrind-out-file="$out.%p" "$prog" 2> /dev/null | cat > /dev/null
  else
    VELT_THREADS=$threads valgrind --tool=cachegrind --cache-sim=no \
      --cachegrind-out-file="$out.%p" "$prog" > "$out.stdout" 2> /dev/null
  fi
}

# least <name> <side> <threads> <sink> <program>: the instructions of a run, least of 3 at 4 threads.
least() {
  local name=$1 side=$2 threads=$3 sink=$4 prog=$5 best="" n i
  local tries=1
  [[ $threads != 1 ]] && tries=3
  for ((i = 0; i < tries; i++)); do
    run "$W/cg/$name-$threads-$side" "$threads" "$sink" "$prog"
    n=$(instr "$W/cg/$name-$threads-$side")
    if [[ -z $best || $n -lt $best ]]; then best=$n; fi
  done
  echo "$best"
}

# row <name> <program> <threads> <sink>
# row <name> <program> <threads> <sink> [head side]
row() {
  local name=$1 prog=$2 threads=$3 sink=$4 hside=${5:-head} b h
  b=$(least "$name" base "$threads" "$sink" "$W/$prog-base")
  h=$(least "$name" "$hside" "$threads" "$sink" "$W/$prog-$hside")
  python3 -I -c 'import sys; n,t,b,h=sys.argv[1],sys.argv[2],int(sys.argv[3]),int(sys.argv[4]); print(f"{n} {t} {b} {h} {100*(h-b)/b:+.2f}%")' \
    "$name" "$threads" "$b" "$h"
}

# The head std with the bound at 10 s (`-10s` rows).
rm -rf "$W/std-head-10s"
cp -r "$HS" "$W/std-head-10s"
sed -i 's/^const STALE_NS: u64 = 10000000;$/const STALE_NS: u64 = 10000000000;/' \
  "$W/std-head-10s/lang/hooks/sched_output.velt"
grep -q '^const STALE_NS: u64 = 10000000000;$' "$W/std-head-10s/lang/hooks/sched_output.velt"

for p in $PRINTING $QUIET; do
  name=$(basename "$p")
  for side in base head h10s; do
    std=$BS
    [[ $side == head ]] && std=$HS
    [[ $side == h10s ]] && std=$W/std-head-10s
    VELT_STD=$std VELT_BUILD_STAMP=off VELT_BUILD_CACHE="$W/cache-$side" \
      "$V" build --release "$HERE/$p.velt" -o "$W/$name-$side"
  done
done

for threads in 1 4; do
  for p in $PRINTING; do
    for sink in file pipe; do
      row "$(basename "$p")-$sink" "$(basename "$p")" "$threads" "$sink"
    done
    row "$(basename "$p")-file-10s" "$(basename "$p")" "$threads" file h10s
  done
  for p in $QUIET; do
    row "$(basename "$p")" "$(basename "$p")" "$threads" file
  done
done
