#!/bin/bash
# #5066 item 2 on a machine with root: system calls by kind of thread, Elmhood's server under 50 test players.
#   strace5066.sh <elmhood checkout (2de7e31e, pnpm install done)> <server binary> <label> [players] [seconds]
# The server runs on processor 0 (a whole core, no quota: strace slows it), the players on the others. Once
# every player is in (30 s), strace attaches to all its threads for <seconds> (10): one file per thread
# (-ff), each call with its time (-ttt) and the time inside it (-T). The threads' names are read from /proc
# before and after. Output in out-<label>/; strace5066sum.py out-<label> prints the counts.
set -u
E=$1; SERVER=$2; L=$3; N=${4:-50}; SECS=${5:-10}
PORT=18666
OUT=$PWD/out-$L; mkdir -p $OUT
JOIN_KEY=load-box taskset -c 0 $SERVER serve --host 127.0.0.1 --port $PORT --town $E/town > $OUT/server.log 2>&1 &
pid=$!
for i in $(seq 1 120); do curl -sf http://127.0.0.1:$PORT/health > /dev/null && break; sleep 0.5; done
ncpu=$(nproc)
(cd $E && JOIN_KEY=load-box ELMHOOD_SERVER_PORT=$PORT taskset -c 1-$((ncpu - 1)) node tools/scripts/load.ts \
   --players $N --minutes 1 --where spread --no-guard) > $OUT/players.txt 2>&1 &
players=$!
sleep 30
names() { for t in /proc/$pid/task/*; do echo "$(basename $t) $(tr ' ' _ < $t/comm)"; done; }
names > $OUT/names-before.txt
ls -l /proc/$pid/fd 2>/dev/null | awk '{print $9, $11}' > $OUT/fds.txt
timeout -s INT $SECS strace -f -ff -ttt -T -o $OUT/tr -p $pid 2> $OUT/strace.log
names > $OUT/names-after.txt
wait $players
kill $pid; wait $pid 2>/dev/null
python3 "$(dirname "$0")/strace5066sum.py" $OUT | tee $OUT/summary.txt
