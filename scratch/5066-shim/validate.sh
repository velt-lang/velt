#!/bin/bash
# #5066: checks the syscall-counting shim (shim.c, LD_PRELOAD) against strace -c -f on the same program:
# loopback, a velt program (built with main 4133b0e495) that runs a WebSocket echo server and a client in
# one process (20,000 round trips, then 100 bursts of 100 messages; loopback.velt, package.velt beside). Each way runs twice, with one worker
# and with the default count. Needs strace, python3 and clang or gcc. Run from this directory:
#   bash validate.sh > result.txt 2>&1
set -u
cd "$(dirname "$0")"
CC=$(command -v clang || command -v gcc)
# The program: built here from the repository at this branch when it isn't beside the script
# (a release velt and its release runtime: cargo build --release -p veltc --bin velt -p velt_support).
if [ ! -x ./loopback ]; then
  ROOT=$(git rev-parse --show-toplevel)
  VELT=${VELT:-$ROOT/target/release/velt}
  VELT_STD=$ROOT/std $VELT build --release loopback.velt -o loopback || exit 1
fi
$CC -O2 -shared -fPIC -o shim.so shim.c -ldl -lpthread || exit 1
uname -a; strace -V | head -1; nproc
for threads in 1 default; do
  for i in 1 2; do
    env=""; [ $threads = 1 ] && env="VELT_THREADS=1"
    env $env strace -f -c -o strace-$threads-$i.txt ./loopback > /dev/null
    rm -f shim-$threads-$i.txt
    env $env LD_PRELOAD=$PWD/shim.so SHIM_OUT=$PWD/shim-$threads-$i.txt ./loopback > /dev/null
    echo "== threads=$threads run $i"
    python3 compare.py strace-$threads-$i.txt shim-$threads-$i.txt
  done
done
