#!/usr/bin/env bash
# Instructions (cachegrind, one thread) of the rows of #4678: two compilers checking and building
# hello, a generated 10,000-line application (scale/app.py), a program calling the methods of an
# object literal using `this` through `any` (which doesn't load std/lang/this_fn/literal_method.velt)
# and one with that literal behind a forwarding proxy (which does, on the head), and the programs
# they build running: those calls (the slot path, which both compilers run), reads of the literal's
# fields through `any` (the `AnyGet` slot that gained the method branch), the proxy's calls,
# bench/proxy/proxy_get.ts, proxy_signal.velt and member_call_route.velt and
# bench/compile/node_misc/proxy_call_loop.velt. Build rows count the compiler alone (cachegrind
# doesn't follow the linker). Linux only (valgrind).
#
#   bench/compile/literal_method_any_instr.sh BASE_TREE HEAD_TREE [WORK]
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
lit() { # <out> <loop body>
  cat > "$1" <<EOF
const o: any = {
  n: 3,
  k: 7,
  step(x: number): number {
    return (x * 2 + this.n) % 1000003;
  },
};
let t = 0;
for (let i = 0; i < 300000; i++) {
  $2
}
console.log(t);
EOF
}
lit "$work/literal_calls.velt" 't = o.step(t + i);'
lit "$work/literal_reads.velt" 't = (t + o.n + o.k + i) % 1000003;'
# The literal behind a proxy whose `get` trap forwards: its methods are read as values.
sed 's/^const o: any = {$/const o: any = new Proxy({/; s/^};$/} as any, { get: (t, k, r) => Reflect.get(t, k, r) });/' \
  "$work/literal_calls.velt" > "$work/proxy_literal.velt"
cp "$here/node_misc/proxy_call_loop.velt" "$here/../proxy/proxy_get.ts" "$here/../proxy/proxy_signal.velt" \
  "$here/../proxy/member_call_route.velt" "$work/"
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
for p in hello app10k literal_calls proxy_literal; do
  dir=$work file=$p.velt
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
run_row() { # <name> <source> [args...]
  local name=$1 src=$2
  shift 2
  for side in base head; do
    tree=$base
    [ $side = head ] && tree=$head
    velt "$tree" build --release "$src" -o "$work/$name.$side" > /dev/null 2>&1
    "$work/$name.$side" "$@" > "$work/$name.$side.out" 2>&1
  done
  # A base that stops with an error (the proxy's call before #4678) has no row.
  b=0
  grep -q TypeError "$work/$name.base.out" || b=$(cg "$work/$name.base" "$@")
  row "run $name $*" "$b" "$(cg "$work/$name.head" "$@")"
}
run_row literal_calls literal_calls.velt
run_row literal_reads literal_reads.velt
run_row proxy_literal proxy_literal.velt
run_row proxy_get proxy_get.ts 100000 proxy
run_row proxy_get proxy_get.ts 100000 plain
run_row proxy_signal proxy_signal.velt
run_row member_call_route member_call_route.velt
run_row proxy_call_loop proxy_call_loop.velt
