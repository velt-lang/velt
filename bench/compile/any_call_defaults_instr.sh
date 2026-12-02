#!/usr/bin/env bash
# Instructions (cachegrind, one thread) of the rows of #4069: two compilers checking and building
# hello and a generated 10,000-line application (scale/app.py), and the programs they build
# running a loop of typed calls of a method with a default, and a loop of calls of it through
# `any` (passing the argument, which both compilers run, and leaving it out, which only a
# compiler with #4069 runs), and the same loops calling a function with a default through its
# value (typed, passing every argument, and through `any`). Linux only (valgrind).
#
#   bench/compile/any_call_defaults_instr.sh BASE_TREE HEAD_TREE [WORK]
#
# Each tree is a checkout with its release compiler and runtime built (`cargo build --release -p
# veltc --bin velt`, `cargo build --release -p velt_rt -p velt_rt_shared`, in <tree>/target);
# each side reads its own std. Prints `| <row> | base | head | change |`.
set -uo pipefail
base=$(cd "$1" && pwd) head=$(cd "$2" && pwd)
work=${3:-$(mktemp -d)}
mkdir -p "$work"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$work/hello.velt"
python3 "$here/scale/app.py" 10000 "$work/app10k" > /dev/null
loop() { # <out> <receiver type> <iterations> <first call's arguments>
  cat > "$1" <<EOF
class P {
  k = 3;
  step(x: number, scale: number = 2): number {
    return (x * scale + this.k) % 1000003;
  }
}
const p: $2 = new P();
let t = 0;
for (let i = 0; i < $3; i++) {
  t = p.step($4);
  t = p.step(t, 3);
}
console.log(t);
EOF
}
loop "$work/typed_calls.velt" P 2000000 "t + i"
loop "$work/any_calls_given.velt" any 300000 "t + i, 2"
loop "$work/any_calls.velt" any 300000 "t + i"
fn_loop() { # <out> <value type> <iterations> <first call's arguments>: the same through a function
  cat > "$1" <<EOF
function step(x: number, scale: number = 2): number {
  return (x * scale + 3) % 1000003;
}
const f: $2 = step;
let t = 0;
for (let i = 0; i < $3; i++) {
  t = f($4);
  t = f(t, 3);
}
console.log(t);
EOF
}
fn_loop "$work/fn_value_calls.velt" "(x: number, scale: number) => number" 2000000 "t + i, 2"
fn_loop "$work/fn_any_calls_given.velt" any 300000 "t + i, 2"
fn_loop "$work/fn_any_calls.velt" any 300000 "t + i"
cg() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d , | awk '{s+=$1} END {print s+0}'
}
row() {
  awk -v n="$1" -v b="$2" -v h="$3" 'BEGIN { if (b == 0) printf "| %s | — | %d | |\n", n, h;
    else printf "| %s | %d | %d | %+.2f%% |\n", n, b, h, (h - b) * 100 / b }'
}
export VELT_THREADS=1 VELT_BUILD_CACHE=off
velt() { VELT_STD="$1/std" "$1/target/release/velt" "${@:2}"; }
for p in hello app10k; do
  dir=$work file=hello.velt
  [ "$p" = app10k ] && dir=$work/app10k file=main.velt
  cd "$dir" || exit 1
  b=$(VELT_STD="$base/std" cg "$base/target/release/velt" check $file)
  h=$(VELT_STD="$head/std" cg "$head/target/release/velt" check $file)
  row "$p check" "$b" "$h"
  for mode in "" "--release"; do
    b=$(VELT_STD="$base/std" cg "$base/target/release/velt" build $mode $file -o "$work/$p.b$mode")
    h=$(VELT_STD="$head/std" cg "$head/target/release/velt" build $mode $file -o "$work/$p.h$mode")
    row "$p build $mode" "$b" "$h"
  done
done
cd "$work" || exit 1
for p in typed_calls any_calls_given any_calls fn_value_calls fn_any_calls_given fn_any_calls; do
  for side in base head; do
    tree=$base
    [ $side = head ] && tree=$head
    velt "$tree" build --release $p.velt -o "$work/$p.$side" > /dev/null 2>&1
    "$work/$p.$side" > "$work/$p.$side.out" 2>&1
  done
  # A base that stops on the default (`any_calls`, `fn_any_calls`) has no row.
  b=0
  grep -q panic "$work/$p.base.out" || b=$(cg "$work/$p.base")
  row "run $p" "$b" "$(cg "$work/$p.head")"
done
