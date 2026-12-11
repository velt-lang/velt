#!/usr/bin/env bash
# What a build costs, per stage: the programs of programs.txt, checked (`velt check`), built
# debug and built `--release`, each in four states of the build cache:
#
#   cold  an empty build cache
#   warm  the same build again, nothing changed
#   body  one `console.log` added at the top of `main`'s body
#   let   one module-level `let` added at the end of the main file
#
# Every build compiles (`VELT_BUILD_STAMP=off`: no executable is reused by its stamp), so `warm`
# is what the caches give a rebuild, not a no-op. Each state starts from the state before it in
# a fresh build cache, and the edited file is restored after each edit.
#
# Wall clock: per stage (`--timings`, `-v` for `check`), the best of RUNS (default 3) runs.
# Instructions: one more pass under cachegrind (`--trace-children=yes`: clang and the linker
# count too), with CG=1 (the default; CG=0 leaves them out); its cold build runs without
# cachegrind unless CG_COLD=1 (a cold release build under cachegrind takes an hour). RUNS=0 CG=1
# counts only, so the counting passes of several programs can run side by side after the timed
# runs (instructions don't depend on the load); table.py merges the lines of a program's passes.
#
# usage: bench/build/measure.sh [program ...]   (all of programs.txt by default)
#   VELT=<velt>         the compiler (default target/release/velt; a release build, with the
#                       release runtime next to it, as an installed toolchain links)
#   WORK=<dir>          builds, caches and the raw results (default target/bench-build)
#   MODES="check debug release"   STATES="cold warm body let"   RUNS=3   CG=1
#   any VELT_* set (VELT_UNITS=2, ...) applies to every build
# Prints one line per program, mode and state: `name mode state wall=<ms> ins=<n> <stage>=<ms>...`
# (also appended to $WORK/results.txt); bench/build/table.py makes a table of them.
set -u
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
VELT=${VELT:-$root/target/release/velt}
WORK=${WORK:-$root/target/bench-build}
MODES=${MODES:-check debug release}
STATES=${STATES:-cold warm body let}
RUNS=${RUNS:-3}
CG=${CG:-1}
export VELT_STD=${VELT_STD:-$root/std}
export VELT_BUILD_STAMP=off
mkdir -p "$WORK"

# The programs: `name main kind` from programs.txt, app10k generated once.
programs() {
  grep -v '^#' "$here/programs.txt" | awk 'NF == 3'
}
app10k() {
  local dir=$WORK/app10k
  [[ -f $dir/main.velt ]] || python3 "$root/bench/compile/scale/app.py" 10000 "$dir" > /dev/null
  echo "$dir/main.velt"
}

# The command of `mode` for `main`, as an array in `cmd`.
command_of() {
  local mode=$1 main=$2
  case $mode in
    check) cmd=("$VELT" check -v "$main") ;;
    debug) cmd=("$VELT" build --timings -o "$WORK/out-$name-debug" "$main") ;;
    release) cmd=("$VELT" build --release --timings -o "$WORK/out-$name-release" "$main") ;;
  esac
}

# The edit of `state` to `main` (body or let), undone by `restore`.
edit() {
  local state=$1 main=$2
  cp "$main" "$WORK/saved-$name.velt"
  case $state in
    body) python3 - "$main" <<'EOF'
import re, sys
p = sys.argv[1]
s = open(p).read()
m = re.search(r"function main\([^)]*\)[^{]*\{\n", s)
assert m, "no main in " + p
s = s[: m.end()] + '  console.log("bench edit");\n' + s[m.end() :]
open(p, "w").write(s)
EOF
      ;;
    let) printf '\nlet benchEdit = %s;\n' "$RANDOM" >> "$main" ;;
  esac
}
restore() {
  [[ -f $WORK/saved-$name.velt ]] && cp "$WORK/saved-$name.velt" "$1" && rm -f "$WORK/saved-$name.velt"
}

# The stages of one run's stderr, `stage=ms ...`, and its total.
# With the CPU time `--timings` gives a stage (its threads and the children it waited for),
# `<stage>_cpu=ms` too: against the stage's wall clock, the cores it kept busy.
stages() {
  grep -E '^velt: [a-z][a-z ]* +[0-9.]+ ms' "$1" | awk '{
    line = $0
    sub(/^velt: /, "", line)
    match(line, / +[0-9.]+ ms/)
    name = substr(line, 1, RSTART - 1)
    ms = substr(line, RSTART, RLENGTH)
    gsub(/ /, "_", name)
    gsub(/[ a-z]/, "", ms)
    printf "%s=%.1f ", name, ms
    if (match(line, /cpu [0-9]+ ms/)) {
      cpu = substr(line, RSTART + 4, RLENGTH - 7)
      printf "%s_cpu=%s ", name, cpu
    }
  }'
}

# One run of `cmd` in `dir`: its stderr goes to `err`. Wall clock in ms on stdout.
timed() {
  local err=$1
  local t0 t1
  t0=$(date +%s%N)
  "${cmd[@]}" < /dev/null > /dev/null 2> "$err"
  t1=$(date +%s%N)
  echo $(((t1 - t0) / 1000000))
}

# Instructions of one run of `cmd` (every process it starts).
# Each process logs to a file of its own: a child's report on its stderr would go to the pipe
# velt reads it from.
instructions() {
  local logs
  logs=$(mktemp -d "$WORK/cg.XXXXXX")
  valgrind --tool=cachegrind --cache-sim=no --trace-children=yes --log-file="$logs/%p" \
    --cachegrind-out-file=/dev/null "${cmd[@]}" < /dev/null > /dev/null 2>&1
  cat "$logs"/* | sed -n 's/.*I *refs: *//p' | tr -d , | awk '{ s += $1 } END { print s + 0 }'
  rm -rf "$logs"
}

# The states in order, each from the one before, in a fresh cache under `cache`; `f` is called
# as `f state` with the state set up and undone after.
states_in() {
  local main=$1 f=$2 cache=$3
  rm -rf "$cache"
  export VELT_BUILD_CACHE=$cache
  for state in $STATES; do
    case $state in
      body | let) edit "$state" "$main" ;;
    esac
    "$f" "$state"
    restore "$main"
  done
}

measure() {
  local name=$1 main=$2
  [[ $main == - ]] && main=$(app10k)
  [[ $main == /* ]] || main=$root/$main
  trap 'restore "$main"' EXIT
  for mode in $MODES; do
    command_of "$mode" "$main"
    declare -A best=() bstages=()
    run_one() {
      local state=$1 err=$WORK/$name.$mode.$state.err ms
      ms=$(timed "$err")
      if [[ -z ${best[$state]:-} || $ms -lt ${best[$state]} ]]; then
        best[$state]=$ms
        bstages[$state]=$(stages "$err")
      fi
    }
    for ((run = 0; run < RUNS; run++)); do
      states_in "$main" run_one "$WORK/cache-$name-$mode"
    done
    declare -A ins=()
    count_one() {
      if [[ $1 == cold && ${CG_COLD:-0} != 1 ]]; then
        "${cmd[@]}" < /dev/null > /dev/null 2>&1
      else
        ins[$1]=$(instructions)
      fi
    }
    if [[ $CG == 1 ]]; then
      states_in "$main" count_one "$WORK/cache-$name-$mode"
    fi
    for state in $STATES; do
      local line="$name $mode $state wall=${best[$state]:-} ins=${ins[$state]:-} ${bstages[$state]:-}"
      echo "$line" | tee -a "$WORK/results.txt"
    done
    unset best bstages ins
  done
  trap - EXIT
}

wanted=("$@")
while read -r name main _kind; do
  if [[ ${#wanted[@]} -gt 0 && ! " ${wanted[*]} " == *" $name "* ]]; then
    continue
  fi
  measure "$name" "$main"
done < <(programs)
