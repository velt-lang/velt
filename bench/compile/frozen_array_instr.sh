#!/usr/bin/env bash
# Instructions (cachegrind, one thread) of #3513's frozen arrays for two built trees: what the
# compilers execute checking, and lowering to VIR (`build --emit=vir`: no backend, no linker),
# hello and a generated 10,000-line application (scale/app.py); and what `--release` programs
# execute for a loop of array writes (`xs[i] = v`, `push`, `pop`, `xs.length = n`) of a type
# the program freezes (`frozen`: each write tests the array's frozen mark) and of one it doesn't
# (`plain`, the same loop without the `Object.freeze`, which a base compiler builds too;
# `boxed`, the same with `number[]` counted because the program shares one, which is what the
# frozen program's arrays are: the frozen row's own baseline). Linux only (valgrind).
#
#   bench/compile/frozen_array_instr.sh BASE_TREE HEAD_TREE [WORK]
#
# Each tree is a checkout with its release compiler and runtime built (`cargo build --release -p
# veltc --bin velt -p velt_rt -p velt_rt_shared`, in <tree>/target); each side reads its own std.
# Prints `<row> <mode> base=<n> head=<n> <change>`; a row the base can't build shows `base=`.
set -uo pipefail
base=$(cd "$1" && pwd) head=$(cd "$2" && pwd)
work=${3:-$(mktemp -d)}
mkdir -p "$work"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$work/hello.velt"
python3 "$here/scale/app.py" 10000 "$work/app10k" > /dev/null
loop() { # <freeze: 1, share: 2, neither: 0>
  cat <<EOF
const table: number[] = [1, 2, 3];
$([ "$1" = 1 ] && echo 'Object.freeze(table);')
$([ "$1" = 2 ] && echo 'const shared = { a: table, b: table };')
function fill(xs: number[], n: number): number {
  let s = 0;
  for (let r = 0; r < 200; r++) {
    xs.length = 0;
    for (let i = 0; i < n; i++) {
      xs.push(i);
    }
    for (let i = 0; i < n; i++) {
      xs[i] = xs[i] * 2 + r;
    }
    while (xs.length > n / 2) {
      s += xs.pop() ?? 0;
    }
  }
  return s;
}
const xs: number[] = [];
console.log(fill(xs, 5000), table.length, Object.isFrozen(table));
EOF
}
loop 1 > "$work/frozen.velt"
loop 2 > "$work/boxed.velt"
loop 0 > "$work/plain.velt"
grind() { # <command...>: instructions of the command
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,
}
compile() { # <tree> <dir> <check|vir> <file>
  local cmd=(check "$4")
  [ "$3" = vir ] && cmd=(build --emit=vir "$4")
  (cd "$2" && VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_STD="$1/std" grind "$1/target/release/velt" "${cmd[@]}")
}
run() { # <tree> <file>: the release program's instructions (empty: it doesn't build)
  local exe="$work/$(basename "$1")-$(basename "$2" .velt)"
  (cd "$work" && VELT_BUILD_CACHE=off VELT_STD="$1/std" "$1/target/release/velt" build --release "$2" -o "$exe") \
    > /dev/null 2>&1 || return 0
  grind "$exe"
}
row() { # <name> <mode> <base> <head>
  awk -v n="$1" -v m="$2" -v b="$3" -v h="$4" \
    'BEGIN { printf "%-8s %-6s base=%s head=%s %s\n", n, m, b, h, (b > 0 ? sprintf("%+.3f%%", 100 * (h - b) / b) : "") }'
}
for spec in hello::hello.velt:check hello::hello.velt:vir app10k:app10k:main.velt:check \
            app10k:app10k:main.velt:vir; do
  IFS=: read -r name dir file mode <<< "$spec"
  row "$name" "$mode" "$(compile "$base" "$work/$dir" "$mode" "$file")" \
    "$(compile "$head" "$work/$dir" "$mode" "$file")"
done
for name in plain boxed frozen; do
  row "$name" run "$(run "$base" "$name.velt")" "$(run "$head" "$name.velt")"
done
