#!/usr/bin/env bash
# Instructions (cachegrind, one thread) of a program that catches 2,000 panics (`catchPanic`:
# std/lang/hooks/unwind.velt `panicRaise`, its bounded flush and its line on stderr), built by two
# compilers in release and debug mode, and what it prints. Linux only.
#
#   bench/compile/panic_catch_instr.sh BASE_TREE BASE_VELT HEAD_TREE HEAD_VELT [WORK]
#
# Each side reads its own std (<tree>/std) and runtime (next to its velt; build its release
# runtime library first). Prints `catch x2000 <mode> base=<n> head=<n> <change>`.
set -uo pipefail
base=$(cd "$1" && pwd) bv=$2 head=$(cd "$3" && pwd) hv=$4
work=${5:-$(mktemp -d)}
mkdir -p "$work"
cat > "$work/catch.velt" <<'EOF'
import { catchPanic } from "velt/task";

async function panics(i: number): Promise<number> {
  if (i >= 0) {
    panic(`caught ${i}`);
  }
  return i;
}

async function main() {
  let caught = 0;
  for (let i = 0; i < 2000; i++) {
    try {
      await catchPanic(() => panics(i));
    } catch (e) {
      caught++;
    }
  }
  console.log(caught);
}
EOF
run() { # <velt> <tree> <mode> <out>: the program's instructions
  local v=$1 t=$2 mode=$3 out=$4 flag=""
  [ "$mode" = release ] && flag="--release"
  rm -f "$work/$out"
  (cd "$work" && VELT_STD="$t/std" "$v" build $flag catch.velt -o "$out" > /dev/null 2>&1)
  [ "$(cd "$work" && "./$out" 2> /dev/null)" = 2000 ] || { echo "$out: did not print 2000" >&2; return; }
  (cd "$work" && VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no \
    --cachegrind-out-file=/dev/null "./$out" 2>&1 > /dev/null | sed -n 's/.*I *refs: *//p' | tr -d ,)
}
for mode in release debug; do
  b=$(run "$bv" "$base" "$mode" "catch.base.$mode")
  h=$(run "$hv" "$head" "$mode" "catch.head.$mode")
  awk -v m="$mode" -v b="$b" -v h="$h" \
    'BEGIN { printf "catch x2000 %s base=%s head=%s %+.2f%%\n", m, b, h, (h - b) * 100 / b }'
done
