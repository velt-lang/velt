#!/usr/bin/env bash
# Instructions (cachegrind) of `velt build` (release `velt`) of a program whose class hierarchy
# has N dispose hooks that keep `this`: a base class of N methods, each calling 3 others
# through `this`, and N subclasses, each overriding 3 of them, with a hook that calls one and
# keeps `this` (#4115's keep walk, velt_vir type_kinds.rs `Keeps`). Linux only (valgrind).
#
#   bench/compile/keeps_this_build_instr.sh BASE_TREE BASE_VELT HEAD_TREE HEAD_VELT [N...]
#
# N defaults to 400 and 800. Each side reads its own std. Prints
# `hooks=<N> base=<n> head=<n> <change>`, after checking both programs print the same.
set -uo pipefail
bt=$(cd "$1" && pwd) bv=$2 ht=$(cd "$3" && pwd) hv=$4
shift 4
sizes=("$@")
[ ${#sizes[@]} -eq 0 ] && sizes=(400 800)
w=$(mktemp -d)
gen() {
  python3 - "$1" > "$2" << 'PY'
import random, sys
n = int(sys.argv[1])
random.seed(1)
out = ["const kept: B[] = [];", "class B {", "  n: number = 0;"]
for k in range(n):
    out += [f"  m{k}(d: number): void {{", "    this.n += 1;", "    if (d > 0) {"]
    out += [f"      this.m{j}(d - 1);" for j in random.sample([x for x in range(n) if x != k], 3)]
    out += ["    }", "  }"]
out += ["  [Symbol.dispose](): void {", "    this.m0(2);", "  }", "}"]
for s in range(n):
    out += [f"class S{s} extends B {{"]
    for j in random.sample(range(n), 3):
        out += [f"  override m{j}(d: number): void {{", "    this.n += 2;", "  }"]
    out += ["  override [Symbol.dispose](): void {", f"    this.m{s}(2);", "    kept.push(this);", "  }", "}"]
out += ["function main() {", "  {", "    using b = new S0();", "  }", "  console.log(kept.length);", "}", "main();"]
print("\n".join(out))
PY
}
count() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,
}
for n in "${sizes[@]}"; do
  gen "$n" "$w/hooks$n.velt"
  b=$(VELT_STD="$bt/std" VELT_BUILD_CACHE=off VELT_HOME="$w/home-base" count "$bv" build "$w/hooks$n.velt" -o "$w/base$n")
  h=$(VELT_STD="$ht/std" VELT_BUILD_CACHE=off VELT_HOME="$w/home-head" count "$hv" build "$w/hooks$n.velt" -o "$w/head$n")
  if ! cmp -s <("$w/base$n") <("$w/head$n"); then
    echo "hooks=$n: the two programs print different output"
  fi
  awk -v n="$n" -v b="$b" -v h="$h" 'BEGIN { printf "hooks=%s base=%s head=%s %+.2f%%\n", n, b, h, (h - b) * 100 / b }'
done
