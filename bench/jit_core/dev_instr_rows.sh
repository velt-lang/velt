#!/usr/bin/env bash
# Instructions (cachegrind) of the `velt dev` JIT host, base against head: a start, and a start
# plus one in-place edit of the program: the host of the edited version. Each run takes a copy of
# a build cache that a `velt build` stored the hook objects in (VELT_PREBUILT_HOOKS=fill) and a
# first `velt dev` linked the hook library in, so the host loads the library (as a warm start
# does). The host is ended with SIGTERM once it waits for changes; its cachegrind file is the
# one whose command line holds `--host`. Linux only.
#
#   dev_instr_rows.sh BASE_VELT HEAD_VELT STD WORK [N=3]
#
# Programs: hello, one calling std's string hooks, and app10k (bench/compile/scale/app.py 10000).
# PROGS (names, space-separated) narrows them.
# STD is the std both sides read (VELT_STD); WORK is a scratch directory. Prints
# `<prog> <side> start=<Ir> reload=<Ir>`, each the least of N runs: the host that started, and
# the host that ran the edited version.
set -euo pipefail
BASE=$1
HEAD=$2
STD=$3
W=$4
N=${5:-3}
HERE=$(cd "$(dirname "$0")" && pwd)
export VELT_STD=$STD
mkdir -p "$W"
W=$(cd "$W" && pwd)
mkdir -p "$W/progs"
printf 'function main() {\n  console.log("Hello, Velt!");\n}\n' >"$W/progs/hello.velt"
# A program calling std's string hooks (trim, case, replace, fill: objects in the library).
printf 'function main() {\n  const s = "  Hello, " + process.argv.length.toString() + "  ";\n  console.log(s.trim().toUpperCase().replaceAll("L", "l").padEnd(20, "-"));\n}\n' >"$W/progs/strs.velt"
[ -d "$W/progs/app10k" ] || python3 "$HERE/../compile/scale/app.py" 10000 "$W/progs/app10k" >/dev/null
edit() {
  local new last
  last=$(grep -n '"' "$1" | tail -1 | cut -d: -f1)
  new=$(awk -v n="$last" 'NR == n { sub(/"/, "\"~") } 1' "$1")
  printf '%s\n' "$new" >"$1"
}
# Wait until log `$1` has at least `$3` lines matching `$2` (at most `$4` s, default 900).
wait_for() {
  local i
  for i in $(seq $((${4:-900} * 10))); do
    [ "$(grep -cE "$2" "$1" 2>/dev/null || true)" -ge "$3" ] && return 0
    sleep 0.1
  done
  echo "timeout waiting for $2" >&2
  return 1
}
# The direct children of process `$1`.
children() {
  cat /proc/"$1"/task/*/children 2>/dev/null || true
}
# One host run of velt `$1` with cache `$2` on dir `$3` file `$4`; `$5` = 1 edits once. Prints Ir.
one() {
  local velt=$1 cache=$2 dir=$3 file=$4 reload=$5 out log pid kids k f hosts
  out=$(mktemp -d "$W/cg.XXXXXX")
  log=$out/log
  cp "$dir/$file" "$dir/$file.orig"
  (cd "$dir" && VELT_HOME=$cache/home VELT_BUILD_CACHE=$cache/bc exec valgrind --tool=cachegrind \
    --cache-sim=no --trace-children=yes --cachegrind-out-file="$out/cg.%p" "$velt" dev -v "$file" \
    >/dev/null 2>"$log") &
  pid=$!
  wait_for "$log" 'waiting for changes' 1
  if [ "$reload" = 1 ]; then
    edit "$dir/$file"
    wait_for "$log" 'velt dev: reloaded in|hot-swapped|restarted' 1
    wait_for "$log" 'waiting for changes' 2
  fi
  kids=$(children "$pid")
  for k in $kids; do
    kill -TERM "$k" 2>/dev/null || true
  done
  sleep 2
  kill -TERM "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  mv "$dir/$file.orig" "$dir/$file"
  # The hosts' files by process id: the first host's start, and with an edit the host that ran
  # the edited version (the programs exit, so the edit starts a host of its own).
  hosts=$(grep -l '^cmd:.*--host' "$out"/cg.* | sort -t. -k2 -n)
  f=$(echo "$hosts" | head -1)
  [ "$reload" = 1 ] && f=$(echo "$hosts" | tail -1)
  [ "$(echo "$hosts" | wc -l)" -gt "$reload" ] || { echo "no host file in $out" >&2; return 1; }
  grep '^summary:' "$f" | awk '{print $2}'
}
min() { sort -n | head -1; }
for prog in ${PROGS:-hello strs app10k}; do
  case $prog in
    app10k) dir=$W/progs/app10k file=main.velt ;;
    *) dir=$W/progs file=$prog.velt ;;
  esac
  for side in base head; do
    velt=$BASE
    [ "$side" = head ] && velt=$HEAD
    filled=$W/filled-$side-$prog
    if [ ! -d "$filled" ]; then
      (cd "$dir" && VELT_HOME=$filled/home VELT_BUILD_CACHE=$filled/bc \
        VELT_PREBUILT_HOOKS=fill "$velt" build "$file" -o "$W/fill-out" >/dev/null 2>&1)
      # A first `velt dev` links the library in the background (none where the program calls no
      # prebuilt hook); wait for its link.
      (cd "$dir" && VELT_HOME=$filled/home VELT_BUILD_CACHE=$filled/bc exec "$velt" dev -v "$file" \
        >/dev/null 2>"$W/link-$side-$prog.log") &
      p=$!
      wait_for "$W/link-$side-$prog.log" 'waiting for changes' 1
      wait_for "$W/link-$side-$prog.log" 'hook library is linked|link failed' 1 60 || true
      for k in $(children "$p"); do kill -TERM "$k" 2>/dev/null || true; done
      kill -TERM "$p" 2>/dev/null || true
      wait "$p" 2>/dev/null || true
    fi
  done
  : >"$W/$prog.instr"
  for _ in $(seq "$N"); do
    for side in base head; do
      velt=$BASE
      [ "$side" = head ] && velt=$HEAD
      run=$W/run-$side-$prog
      rm -rf "$run"
      cp -R "$W/filled-$side-$prog" "$run"
      s=$(one "$velt" "$run" "$dir" "$file" 0)
      r=$(one "$velt" "$run" "$dir" "$file" 1)
      echo "$side $s $r" >>"$W/$prog.instr"
    done
  done
  for side in base head; do
    col() { awk -v s="$side" -v c="$1" '$1 == s { print $c }' "$W/$prog.instr" | min; }
    s=$(col 2)
    r=$(col 3)
    echo "$prog $side start=$s reload=$r (Ir, least of $N)"
  done
done
