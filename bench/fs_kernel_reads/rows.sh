#!/bin/bash
# Rows of #5066 / the kernel file reads: hop.velt built by one compiler against two std trees (base,
# head), run alternating REPS times: busy (a task doing 10 ms of work at 20 Hz) and idle, unthrottled
# on processor 0 and at 1/16 of a processor (a systemd user scope, CPUQuota=6.25%), reading
# /proc/self/stat and a small disk file 15 times in a row. The throttled busy runs take the
# unthrottled run's work figure. Linux with systemd user scopes.
#   VELT=<velt binary> BASE_STD=<std dir> HEAD_STD=<std dir> bench/fs_kernel_reads/rows.sh <out dir>
# Prints the table (table.py): per setting the median over the runs of each run's median, ms.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=${1:?out dir}; REPS=${REPS:-3}
mkdir -p "$OUT/out"
echo small > "$OUT/disk.txt"
VELT_STD=$BASE_STD "$VELT" build --release "$HERE/hop.velt" -o "$OUT/hop-base" >/dev/null
VELT_STD=$HEAD_STD "$VELT" build --release "$HERE/hop.velt" -o "$OUT/hop-head" >/dev/null
for rep in $(seq 1 "$REPS"); do
  for v in base head; do
    for file in proc disk; do
      [ $file = proc ] && F=/proc/self/stat || F=$OUT/disk.txt
      for b in busy idle; do
        [ $b = busy ] && B=1 || B=0
        free=$OUT/out/$v-$b-free-$file-$rep.out
        timeout 120 taskset -c 0 env BUSY=$B HOP_FILE="$F" "$OUT/hop-$v" > "$free" 2>&1
        U=$(grep -o "= [0-9]*" "$free" | head -1 | tr -dc 0-9)
        timeout 120 systemd-run --user --scope --quiet -p CPUQuota=6.25% taskset -c 0 \
          env BUSY=$B UNITS="${U:-0}" HOP_FILE="$F" "$OUT/hop-$v" > "$OUT/out/$v-$b-lite-$file-$rep.out" 2>&1
      done
    done
  done
done
python3 "$HERE/table.py" "$OUT/out"
