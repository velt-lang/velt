#!/usr/bin/env bash
# usage: bench/http/workers/sigx/profile.sh <server binary with symbols> <path> <out dir> [threads]
# perf record (cpu-clock, call graphs) of one server process on core 0 while wrk loads it from
# the other cores for 10 s, then the flat profile (self time per symbol) and the profile by
# caller. Build the binary with symbols: build.sh's binaries are stripped (the release link's
# -s); README.md shows the linker wrapper that keeps them. threads: VELT_THREADS (default 1).
set -euo pipefail
bin=$1 path=$2 out=$3 threads=${4:-1}
perf=${PERF:-perf}
port=${PORT:-3000}
cores=$(nproc)
mkdir -p "$out"
PORT=$port VELT_THREADS=$threads setsid taskset -c 0-$((threads - 1)) "$bin" > /dev/null 2>&1 &
pid=$!
trap 'kill -- -$pid 2> /dev/null || true' EXIT
for _ in $(seq 100); do curl -sf "http://127.0.0.1:$port$path" -o /dev/null && break; sleep 0.1; done
wcpus="$threads-$((cores - 1))"
taskset -c "$wcpus" wrk -t 2 -c 64 -d 5s "http://127.0.0.1:$port$path" > /dev/null
taskset -c "$wcpus" wrk -t 2 -c 64 -d 12s "http://127.0.0.1:$port$path" > "$out/wrk.txt" &
wrk_pid=$!
sleep 1
"$perf" record -e cpu-clock -F 4999 -g -p "$pid" -o "$out/perf.data" -- sleep 10 2> /dev/null
wait $wrk_pid
# head closes the pipe early: perf report's SIGPIPE is expected.
set +o pipefail
"$perf" report -i "$out/perf.data" --no-children --sort dso,symbol --stdio -g none 2> /dev/null \
  | grep -E '^ +[0-9]' | head -60 > "$out/flat.txt"
"$perf" report -i "$out/perf.data" --no-children --sort dso --stdio 2> /dev/null \
  | grep -E '^ +[0-9]' > "$out/dso.txt"
"$perf" report -i "$out/perf.data" --children --sort symbol --stdio -g none 2> /dev/null \
  | grep -E '^ +[0-9]' | head -60 > "$out/children.txt"
echo "wrote $out/flat.txt, dso.txt, children.txt"
