#!/usr/bin/env bash
# The run-time stress suite (README.md) on Linux and macOS: builds each program in tests/stress
# (debug, and release unless STRESS_MODES says otherwise) with this checkout's `velt`, then runs
# them round after round, each round with a new seed and the next combination of VELT_THREADS
# and VELT_RESCUE, until STRESS_MINUTES pass. A run fails when it exits non-zero, does not end
# with its `ok` line, prints a `velt debug-alloc:` report, leaves blocks or heap strings
# unfreed (`VELT_RC_STATS=1`), or outlives STRESS_RUN_LIMIT seconds. Every failure is kept in
# STRESS_OUT with its seed and environment, to run again by hand; the script exits 1 if any.
#
#   tests/stress/run.sh                          # 20 minutes, debug and release
#   STRESS_MINUTES=60 tests/stress/run.sh        # the soak
#   STRESS_ONLY=tcp,timers STRESS_MODES=debug tests/stress/run.sh
#
# VELT: the `velt` to use (default: target/debug/velt, built if missing). STRESS_VALGRIND=1 runs
# each program under valgrind's memcheck (README.md "Sanitizers"; set STRESS_RUN_LIMIT higher).
set -uo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
minutes="${STRESS_MINUTES:-20}"
modes="${STRESS_MODES:-debug release}"
only="${STRESS_ONLY:-}"
limit="${STRESS_RUN_LIMIT:-300}"
scale="${STRESS_SCALE:-1}"
out="${STRESS_OUT:-$root/target/stress}"
threads_list="${STRESS_THREADS:-1 2 4 8}"

velt="${VELT:-}"
if [ -z "$velt" ]; then
  velt="$root/target/debug/velt"
  if [ ! -x "$velt" ]; then
    # `velt build` links the support archive next to it (velt_link `find_runtime_lib`).
    (cd "$root" && cargo build -q -p veltc -p velt_support) || exit 1
  fi
fi
export VELT_STD="${VELT_STD:-$root/std}"
mkdir -p "$out/bin" "$out/fail"

programs=()
for f in "$here"/*.velt; do
  name="$(basename "$f" .velt)"
  case "$name" in common | package) continue ;; esac
  if [ -n "$only" ] && [[ ",$only," != *",$name,"* ]]; then
    continue
  fi
  # A program for another OS (`// requires: unix` on Windows is the other script's to skip).
  programs+=("$name")
done
if [ ${#programs[@]} -eq 0 ]; then
  echo "stress: no program selected" >&2
  exit 2
fi

echo "stress: ${programs[*]}; modes: $modes; ${minutes} min; threads: $threads_list"
for mode in $modes; do
  for name in "${programs[@]}"; do
    flag=""
    [ "$mode" = release ] && flag="--release"
    if ! "$velt" build $flag "$here/$name.velt" -o "$out/bin/$name-$mode" >"$out/bin/$name-$mode.log" 2>&1; then
      echo "stress: FAIL build $name ($mode)"
      cat "$out/bin/$name-$mode.log"
      exit 1
    fi
  done
done

# The leak verdict of `VELT_RC_STATS=1`'s line: blocks and heap strings allocated, all freed
# (`blocks A + alloc S == freed F + free T`, as the goldens' runner reads it). None after a
# caught panic where its frames have no cleanup pads (Windows), which std reports with
# `rc stats: std caught a panic`, as std's test runner skips it (std/test/plan.velt).
balanced() {
  local line a f s t
  grep -qx 'rc stats: std caught a panic' "$1" && return 0
  line="$(grep -E '^rc stats: retain=' "$1" | tail -n 1)"
  [ -n "$line" ] || return 1
  a="$(sed -E 's/.*blocks=([0-9]+)\/([0-9]+).*/\1/' <<<"$line")"
  f="$(sed -E 's/.*blocks=([0-9]+)\/([0-9]+).*/\2/' <<<"$line")"
  s="$(sed -E 's/.* alloc=([0-9]+).*/\1/' <<<"$line")"
  t="$(sed -E 's/.* free=([0-9]+).*/\1/' <<<"$line")"
  [ $((a + s)) -eq $((f + t)) ]
}

# `timeout` is GNU coreutils' (macOS: `gtimeout` from coreutils, else none).
tmo=""
if command -v timeout >/dev/null 2>&1; then tmo="timeout -k 10 $limit"
elif command -v gtimeout >/dev/null 2>&1; then tmo="gtimeout -k 10 $limit"; fi

vg=""
if [ "${STRESS_VALGRIND:-0}" = 1 ]; then
  vg="valgrind -q --error-exitcode=9 --suppressions=$here/valgrind.supp"
fi

end=$(($(date +%s) + minutes * 60))
runs=0
fails=0
round=0
while [ "$(date +%s)" -lt "$end" ]; do
  for threads in $threads_list; do
    for rescue in 0 1; do
      # One worker has no stall monitor unless VELT_RESCUE=1 asks for it: both are runs.
      for mode in $modes; do
        for name in "${programs[@]}"; do
          [ "$(date +%s)" -lt "$end" ] || break 4
          round=$((round + 1))
          seed=$((round * 7919 + $$ % 1000))
          log="$out/run.log"
          env_desc="STRESS_SEED=$seed STRESS_SCALE=$scale VELT_THREADS=$threads VELT_RESCUE=$rescue VELT_RC_STATS=1"
          [ "$mode" = debug ] && env_desc="$env_desc VELT_DEBUG_ALLOC=1"
          # shellcheck disable=SC2086
          env $env_desc $tmo $vg "$out/bin/$name-$mode" >"$log.out" 2>"$log.err"
          code=$?
          runs=$((runs + 1))
          why=""
          if [ $code -eq 124 ] || [ $code -eq 137 ]; then
            why="no end within ${limit}s"
          elif [ $code -eq 9 ] && [ -n "$vg" ]; then
            why="valgrind error"
          elif [ $code -ne 0 ]; then
            why="exit $code"
          elif [ "$(tail -n 1 "$log.out")" != "ok $name" ]; then
            why="no ok line"
          elif grep -q 'velt debug-alloc:' "$log.err"; then
            why="debug-alloc report"
          elif ! balanced "$log.err"; then
            why="leak: $(grep -E '^rc stats: ' "$log.err" | tail -n 1)"
          fi
          if [ -n "$why" ]; then
            fails=$((fails + 1))
            keep="$out/fail/$name-$mode-$seed"
            mkdir -p "$keep"
            cp "$log.out" "$keep/stdout"
            cp "$log.err" "$keep/stderr"
            echo "$env_desc $out/bin/$name-$mode" >"$keep/command"
            echo "stress: FAIL $name ($mode) $env_desc: $why"
            grep -E 'FAIL|panic|debug-alloc|Uncaught|rc stats|Invalid|uninitialised' "$log.out" "$log.err" | head -n 5 | sed 's/^/    /'
          fi
        done
      done
    done
  done
done

echo "stress: $runs runs, $fails failed (kept in $out/fail)"
[ $fails -eq 0 ]
