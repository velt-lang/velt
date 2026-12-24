#!/usr/bin/env bash
# usage: bench/http/workers/sigx/run.sh <runtime> <procs> <path> [runs] [seconds]
#   runtime: velt | velt-sigx | velt-serve | node | bun (velt-sigx: VELT_SIGX_BIN, sigx itself)
#   procs: server processes (Node: cluster workers; velt-serve: one process, VELT_THREADS=procs)
#   path: /table or /small       runs: measured runs after one warm-up (default 3), each <seconds>
# The servers run on cores 0..procs-1 (taskset) and wrk on the cores left over (all cores when
# none are left: the row is marked "shared"). Prints one line per run:
#   runtime procs path run req/s p50 p99 cpu_us_per_req rss_total_mb rss_per_proc_mb wrk_cpus
# CPU per request is the servers' user+sys time over the run (/proc/<pid>/stat, all processes,
# Node's primary included) divided by the requests wrk completed.
# Needs: VELT_BIN and VELT_SERVE_BIN (velt-provider and velt-provider-serve from build.sh),
# node 22, bun, wrk.
set -euo pipefail
runtime=$1 procs=$2 path=$3 runs=${4:-3} secs=${5:-10}
here=$(cd "$(dirname "$0")" && pwd)
cores=$(nproc)
port=${PORT:-3000}
conns=${CONNS:-64}
srv_cpus="0-$((procs - 1))"
if ((procs < cores)); then
  wrk_cpus="$procs-$((cores - 1))"
else
  wrk_cpus="0-$((cores - 1))"
fi
wrk_threads=$(($(taskset -c "$wrk_cpus" nproc)))
hz=$(getconf CLK_TCK)

# The binary a runtime serves with: it must be set and executable, or the run would measure a
# closed port.
need_bin() {
  if [[ -z $2 || ! -x $2 ]]; then
    echo "run.sh: $1 is not set to an executable (${2:-unset}): build it with build.sh" >&2
    exit 1
  fi
}

pids=()
start() {
  case $runtime in
    velt | velt-sigx)
      bin=${VELT_BIN:-}
      [[ $runtime == velt-sigx ]] && bin=${VELT_SIGX_BIN:-}
      need_bin "$([[ $runtime == velt-sigx ]] && echo VELT_SIGX_BIN || echo VELT_BIN)" "$bin"
      for _ in $(seq "$procs"); do
        PORT=$port VELT_THREADS=1 setsid taskset -c "$srv_cpus" "$bin" > /dev/null 2>&1 &
        pids+=($!)
      done ;;
    velt-serve)
      need_bin VELT_SERVE_BIN "${VELT_SERVE_BIN:-}"
      PORT=$port VELT_THREADS=$procs setsid taskset -c "$srv_cpus" "$VELT_SERVE_BIN" > /dev/null 2>&1 &
      pids+=($!) ;;
    node)
      WORKERS=$procs PORT=$port setsid taskset -c "$srv_cpus" node "$here/node/server.mjs" > /dev/null 2>&1 &
      pids+=($!) ;;
    bun)
      for _ in $(seq "$procs"); do
        PORT=$port setsid taskset -c "$srv_cpus" bun "$here/node/bun-server.mjs" > /dev/null 2>&1 &
        pids+=($!)
      done ;;
    *) echo "unknown runtime $runtime" >&2; exit 2 ;;
  esac
  local up=0
  for _ in $(seq 100); do
    if curl -sf "http://127.0.0.1:$port$path" -o /dev/null; then
      up=1
      break
    fi
    sleep 0.1
  done
  if ((up == 0)); then
    echo "run.sh: the $runtime server did not answer $path on port $port within 10 s" >&2
    exit 1
  fi
  sleep 0.5
}
stop() {
  for p in "${pids[@]}"; do kill -- "-$p" 2> /dev/null || true; done
  for p in "${pids[@]}"; do while kill -0 "$p" 2> /dev/null; do sleep 0.1; done; done
}
trap stop EXIT

# Every server process: the started ones and their children (Node's cluster workers).
all_pids() {
  local p
  for p in "${pids[@]}"; do
    echo "$p"
    cat /proc/"$p"/task/*/children 2> /dev/null | tr ' ' '\n' | grep -v '^$' || true
  done
}
cpu_ticks() {
  local t=0 p
  for p in $(all_pids); do
    t=$((t + $(awk '{ print $14 + $15 }' /proc/"$p"/stat 2> /dev/null || echo 0)))
  done
  echo $t
}
rss_kb() {
  for p in $(all_pids); do awk '/VmRSS/ { print $2 }' /proc/"$p"/status 2> /dev/null; done
}

start
taskset -c "$wrk_cpus" wrk -t "$wrk_threads" -c "$conns" -d 5s "http://127.0.0.1:$port$path" > /dev/null
for run in $(seq "$runs"); do
  c0=$(cpu_ticks)
  out=$(taskset -c "$wrk_cpus" wrk -t "$wrk_threads" -c "$conns" -d "${secs}s" --latency "http://127.0.0.1:$port$path")
  c1=$(cpu_ticks)
  reqs=$(awk '/requests in/ { print $1 }' <<< "$out")
  if [[ -z $reqs || $reqs == 0 ]]; then
    echo "run.sh: wrk completed no requests against the $runtime server (run $run)" >&2
    exit 1
  fi
  rps=$(awk '/Requests\/sec/ { print $2 }' <<< "$out")
  p50=$(awk '$1 == "50%" { print $2 }' <<< "$out")
  p99=$(awk '$1 == "99%" { print $2 }' <<< "$out")
  errs=$(awk '/Non-2xx|Socket errors/' <<< "$out" | tr '\n' ' ')
  # Ignore wrk workers' processes: only servers are counted.
  rss=$(rss_kb | awk '{ s += $1; n++ } END { printf "%.1f %.1f", s / 1024, (n > 1 ? s / 1024 / n : s / 1024) }')
  nprocs=$(all_pids | wc -l)
  cpu_us=$(awk -v t=$((c1 - c0)) -v hz="$hz" -v r="$reqs" 'BEGIN { printf "%.1f", t / hz * 1e6 / r }')
  shared=""
  ((procs >= cores)) && shared=" shared"
  echo "$runtime $procs $path $run $rps $p50 $p99 $cpu_us $rss $nprocs wrk:$wrk_cpus$shared $errs"
done
