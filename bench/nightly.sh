#!/usr/bin/env bash
# Nightly benchmark guard (Linux): counts the instructions each benchmark executes and compares
# them with a baseline from an earlier run. Instructions, not time: a CI runner shares its
# machine, so wall time varies by tens of percent from run to run, while the instruction count of
# one program is the same every time (VELT_THREADS=1 and VELT_RESCUE=0 keep the async benchmarks
# on one worker).
#
#   bench/nightly.sh [--baseline FILE] [--out FILE] [--threshold PERCENT] [--warn PERCENT]
#                    [--velt PATH] [--no-node] [--skip-unbuilt] [--counts FILE]
#
# Builds velt (release) unless --velt is given, builds the benchmarks below (LLVM, --release),
# runs each once natively (it must succeed; its time is shown, not compared) and once under
# valgrind's cachegrind for the count, plus the instructions of `velt check --std` over the
# whole standard library (every file, every definition: parsing and type checking). Writes the counts to --out (default:
# $TARGET/bench-nightly/counts.tsv) and prints a Markdown table. With a baseline,
# it exits 1 when a benchmark executes more than PERCENT (default 3, the review rule) more
# instructions. Counts repeat to within 0.1%, so the band needs no room for noise.
# compile/check_all_std is compared per code line of std/ (its row has a fourth column, the
# non-blank, non-comment lines of std/**/*.velt, its tests aside): the standard library grows with almost every
# feature, and checking more of it is not a slowdown, while checking each line more slowly is. A
# baseline row without the lines is compared in total.
# Benchmarks with a Node version (bench/node/<name>.js, bench/json/node/<name>.js) also run under
# `node`, best of 3 interleaved, and a second table marks each one where Velt takes longer than
# Node (wall time, so it is reported, not failed; the times go to <out>.node.tsv); `--no-node`
# leaves that out.
# The pull request's check (`pr-bench` in ci.yml, #5337) runs this script twice, with the
# base's velt and std ($VELT_STD, else this tree's std) and with the head's, then compares the
# two counts files: `--counts FILE` compares FILE with --baseline without building or running
# anything (bench/nightly_compare.py), and `--warn PERCENT` marks a benchmark grown by more
# than PERCENT without failing. `--skip-unbuilt` leaves out a benchmark velt can't build or
# whose program fails (the base's run: a benchmark the head adds, perhaps for a crash the head
# fixes) instead of stopping; the head's run goes without it and fails on either.
# `--regressed FILE` (with --counts) writes the names of the benchmarks over the limit to FILE.
# NIGHTLY_BENCHES="<file.velt> …" counts only those benchmarks (an A/B of a few; pr-bench's
# second count; the script's test), and NIGHTLY_RUNS=N counts each N times and keeps the fewest
# instructions: some programs' counts vary from run to run (weakmap_handlers by up to 7%), and
# pr-bench counts a benchmark it finds over the limit again 3 times on both sides before failing.
# Needs: cargo, clang, valgrind, python3.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
PYTHON=$(command -v python3 || command -v python)
BASELINE=
OUT_FILE=
THRESHOLD=3
WARN=
VELT=
NO_NODE=
SKIP_UNBUILT=
COUNTS=
REGRESSED=
while [ $# -gt 0 ]; do
  case "$1" in
    --baseline) BASELINE=$2; shift 2 ;;
    --out) OUT_FILE=$2; shift 2 ;;
    --threshold) THRESHOLD=$2; shift 2 ;;
    --warn) WARN=$2; shift 2 ;;
    --velt) VELT=$2; shift 2 ;;
    --no-node) NO_NODE=1; shift ;;
    --skip-unbuilt) SKIP_UNBUILT=1; shift ;;
    --counts) COUNTS=$2; shift 2 ;;
    --regressed) REGRESSED=$2; shift 2 ;;
    *) echo "usage: bench/nightly.sh [--baseline FILE] [--out FILE] [--threshold PERCENT] [--warn PERCENT] [--velt PATH] [--no-node] [--skip-unbuilt] [--counts FILE [--regressed FILE]]" >&2; exit 2 ;;
  esac
done
if [ -n "$COUNTS" ]; then
  exec "$PYTHON" "$HERE/nightly_compare.py" "$COUNTS" "$BASELINE" "$THRESHOLD" /dev/null "$WARN" "$REGRESSED"
fi
# The std the benchmarks and the check of std are built with.
STD=${VELT_STD:-$ROOT/std}
TARGET=${CARGO_TARGET_DIR:-$ROOT/target}
OUT="$TARGET/bench-nightly"
mkdir -p "$OUT"
OUT_FILE=${OUT_FILE:-$OUT/counts.tsv}

if [ -z "$VELT" ]; then
  echo "building velt (release) and the runtime..." >&2
  cargo build --release -q -p veltc --manifest-path "$ROOT/Cargo.toml"
  VELT="$TARGET/release/velt"
fi

# The benchmarks: CPU-bound programs whose work does not depend on timing (bench/async/timers
# sleeps, the HTTP and database benchmarks need servers and load generators). bench/fetch is the
# `fetch` client against a server in the same process, over loopback: its count repeats to within
# about 0.2% (#601). bench/fetch/tls_h2 stays out: a throughput benchmark of HTTP/2 against
# HTTP/1.1 over TLS, 40,000 requests by default, compared by hand (docs/internals/design/http2.md).
# Each runs with no arguments: one that takes a mode on its command line lives in a directory not
# listed here (bench/half, bench/shared, bench/map_keys; a test in
# crates/veltc/tests/bench_programs.rs checks).
BENCHES=("$ROOT"/bench/*.velt "$ROOT"/bench/iter/*.velt "$ROOT"/bench/json/*.velt
  "$ROOT"/bench/strings_utf16/*.velt "$ROOT"/bench/stdport/*.velt "$ROOT"/bench/spread_order/*.velt
  "$ROOT"/bench/fetch/loopback.velt)
# NIGHTLY_EXTRA_DIRS="typical …": also the benchmarks in bench/<dir>/*.velt (for an A/B of a change).
for dir in ${NIGHTLY_EXTRA_DIRS:-}; do
  BENCHES+=("$ROOT/bench/$dir"/*.velt)
done
# Not programs (as in crates/veltc/tests/bench_programs.rs): a directory's package manifest
# (`package.velt`, the benchmarks there depend on the repository's packages) and the modules a
# program imports (`_name.velt`).
programs=()
for src in "${BENCHES[@]}"; do
  case "$(basename "$src")" in
    package.velt | _*) ;;
    *) programs+=("$src") ;;
  esac
done
BENCHES=("${programs[@]}")
for name in await_chain await_deep hot_loop fanout_all fanout_all_throwing all_small_stored \
  all_started spawn_many channel_pipeline timers_fire timers_due_join timers_due_stored timers_due_in_promise \
  timers_due_reversed top_level_await timer_await timer_await_top \
  promise_identity_loop root_yields root_yields_after_all inline_all_yields \
  inline_all_yields_twice inline_all_settled inline_all_handler promise_settle \
  all_converted_first race_converted_ok; do
  BENCHES+=("$ROOT/bench/async/$name.velt")
done
# Set and empty: none (only the check of std, which every run counts).
if [ -n "${NIGHTLY_BENCHES+set}" ]; then
  read -r -a BENCHES <<< "$NIGHTLY_BENCHES" || BENCHES=()
fi

# count <name> <command...>: one line "<name>\t<instructions>\t<native ms>" on stdout.
count() {
  local name=$1; shift
  "$PYTHON" - "$name" "$@" <<'EOF'
import os, re, subprocess, sys, time
name, cmd = sys.argv[1], sys.argv[2:]
env = dict(os.environ, VELT_THREADS="1")
# The async benchmarks spawn in long polls: without this, the runtime's rescue of a stalled
# worker starts spares and moves tasks whenever a thread waits for its turn, which under valgrind
# (one thread at a time) depends on timing (#1673).
if name.startswith("async/"):
    env["VELT_RESCUE"] = "0"
t = time.perf_counter()
subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, env=env)
ms = (time.perf_counter() - t) * 1000
grind = ["valgrind", "--tool=cachegrind", "--cache-sim=no", "--cachegrind-out-file=/dev/null"]
# NIGHTLY_RUNS: the fewest instructions of that many runs (a count that varies from run to run).
counts = []
for _ in range(int(os.environ.get("NIGHTLY_RUNS") or 1)):
    r = subprocess.run(grind + cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, env=env, text=True)
    m = re.search(r"I\s+refs:\s+([\d,]+)", r.stderr)
    if r.returncode != 0 or not m:
        sys.exit(f"{name}: cachegrind failed (exit {r.returncode}):\n{r.stderr[-2000:]}")
    counts.append(int(m.group(1).replace(",", "")))
print(f"{name}\t{min(counts)}\t{ms:.0f}", flush=True)
EOF
}

# against_node <name> <velt exe> <node script>: one line "<name>\t<velt ms>\t<node ms>", the best
# of 3 interleaved runs of each (wall time, so only a guide: the job doesn't fail on it). When
# either program fails, it prints a note on stderr and no line.
against_node() {
  "$PYTHON" - "$@" <<'EOF'
import subprocess, sys, time
name, exe, script = sys.argv[1:]
best = {}
for _ in range(3):
    for k, cmd in (("velt", [exe]), ("node", ["node", script])):
        t = time.perf_counter()
        try:
            r = subprocess.run(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True)
            failed = f"exited {r.returncode}:\n{r.stderr[-500:]}" if r.returncode != 0 else None
        except OSError as e:
            failed = f"did not start: {e}"
        if failed:
            print(f"{name}: {k} {failed}\n(not compared with Node)", file=sys.stderr)
            sys.exit(0)
        best[k] = min(best.get(k, float("inf")), time.perf_counter() - t)
print(f"{name}\t{best['velt'] * 1000:.0f}\t{best['node'] * 1000:.0f}", flush=True)
EOF
}

# The compressed inputs of bench/stdport's decompression rows, made by its Rust side's encoders
# as bench/stdport/run.sh makes them (only gen_inputs is built, in a directory of its own).
case " ${BENCHES[*]} " in
  *"/bench/stdport/"*)
    echo "building bench/stdport's gen_inputs..." >&2
    cargo build --release -q --manifest-path "$ROOT/bench/stdport/rust/Cargo.toml" \
      --target-dir "$OUT/stdport-rust" --bin gen_inputs
    export STDPORT_INPUTS="$OUT/stdport-inputs"
    "$OUT/stdport-rust/release/gen_inputs" "$STDPORT_INPUTS"
    ;;
esac

# The programs' temporary directory is this run's own: pr-bench runs the base and the head at once,
# and a benchmark writing a fixed name under tmpdir() (stdport/fs_tree) had one run remove the
# other's files.
export TMPDIR="$OUT/tmp"
mkdir -p "$TMPDIR"

NODE_FILE="${OUT_FILE%.tsv}.node.tsv"
: > "$OUT_FILE"
: > "$NODE_FILE"
for src in "${BENCHES[@]}"; do
  rel=${src#"$ROOT/bench/"}
  name=${rel%.velt}
  exe="$OUT/$(echo "$name" | tr '/' '_')"
  echo "$name" >&2
  if ! VELT_STD="$STD" "$VELT" build --release --backend llvm "$src" -o "$exe" >&2; then
    [ -n "$SKIP_UNBUILT" ] || exit 1
    echo "$name: velt can't build it; left out" >&2
    continue
  fi
  if ! line=$(count "$name" "$exe"); then
    [ -n "$SKIP_UNBUILT" ] || exit 1
    echo "$name: its program fails; left out" >&2
    continue
  fi
  echo "$line" >> "$OUT_FILE"
  # The Node version of the same program, when there is one (bench/node/, bench/json/node/).
  js="$(dirname "$src")/node/$(basename "$name").js"
  if [ -z "$NO_NODE" ] && [ -f "$js" ] && command -v node > /dev/null; then
    against_node "$name" "$exe" "$js" >> "$NODE_FILE"
  fi
done
echo "compile/check_all_std" >&2
# Code lines only: documentation added to std/ would otherwise lower the cost per line and hide a
# slowdown of the same size. Not blank lines, `//` lines, or the lines of a comment that starts a
# line (`/** … */`).
std_lines=$(find "$STD" -name '*.velt' ! -name '*.test.velt' -exec cat {} + | awk '
  block { if (/\*\//) block = 0; next }
  /^[ \t]*(\/\/|$)/ { next }
  /^[ \t]*\/\*/ { if (!/\*\//) block = 1; next }
  { n++ }
  END { print n + 0 }')
# `--std` checks every definition, as with laziness off: a program checks only the std
# definitions it reaches (docs/internals/design/lazy-std.md), and the row measures all of std.
row=$(VELT_STD="$STD" count "compile/check_all_std" "$VELT" check --std)
printf '%s\t%s\n' "$row" "$std_lines" >> "$OUT_FILE"

"$PYTHON" "$HERE/nightly_compare.py" "$OUT_FILE" "$BASELINE" "$THRESHOLD" "$NODE_FILE" "$WARN"
