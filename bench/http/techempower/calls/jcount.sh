#!/bin/bash
# Call counts per /json request (#4522), debug servers teA (#4540 head) and teB (+#4556), at 1 and
# 4 workers: oha keep-alive, 64 connections, N requests; counters from the VELT_SCHED_DEBUG line
# (last one after the load), divided by N. Light: a debug build, small N.
# S: the directory holding the servers te<variant> (each built from bench/http/techempower/server.velt
# against a std tree that add-counters.sh patched) and the logs.
S=${S:?set S to the work directory}
N=${N:-20000}
PORT=18431
for v in ${VARIANTS:-A B}; do
  for th in ${THREADS:-1 4}; do
    log=$S/jc-$v-$th.err
    VELT_THREADS=$th VELT_SCHED_LEAD=${LEAD:-1} VELT_SCHED_DEBUG=500 perl -e 'setpgrp; alarm shift; exec @ARGV' 120 "$S/te$v" $PORT > /dev/null 2> "$log" &
    pid=$!
    for k in $(seq 1 50); do
      curl -s -o /dev/null "http://127.0.0.1:$PORT/json" && break
      perl -e 'select(undef,undef,undef,0.1)'
    done
    # timing: waits for the server's port, polled
    before=$(grep -o 'rdata=[0-9]* rempty=[0-9]* rgate=[0-9]* send=[0-9]*' "$log" | tail -1)
    oha -n "$N" -c 64 --no-tui "http://127.0.0.1:$PORT/json" > "$S/jc-$v-$th.oha" 2>&1
    perl -e 'select(undef,undef,undef,1.2)'
    # timing: one debug line (500 ms) after the load
    after=$(grep -o 'rdata=[0-9]* rempty=[0-9]* rgate=[0-9]* send=[0-9]* spart=[0-9]* roff=[0-9]* soff=[0-9]* mig=[0-9]* moves=[0-9]* wakes=[0-9]* lend=[0-9]* lturns=[0-9]*' "$log" | tail -1)
    kill -TERM -- -$pid 2>/dev/null || kill $pid
    wait $pid 2>/dev/null
    ok=$(grep -E "Success rate" "$S/jc-$v-$th.oha" | tr -s ' ')
    echo "$v T$th N=$N |$ok| before: $before | after: $after"
  done
done
