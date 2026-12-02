#!/usr/bin/env python3
"""A file of n functions, each a loop holding 10 closures (every odd one calls the even one before
it, `c1 = (x) => c0(x) + i + 7`; the even ones capture a string), each function called once from
`main`, which velt inlines them all into.

usage: held_closures.py <n> <sum|print> <out.velt>

`sum` adds the results up in `main` (`t += fN()`). Once the closure calls are direct, clang
inlines the closures, and each loop's sum is a recurrence over the string's length. LLVM's loop
strength reduction then follows every loop's exit value through the additions into all the code
after it: quadratic in the loops of `main`. `print` prints each result instead.
Measure with `velt build --release --emit llvm` and `clang -O3 -c -ftime-report` on the IR.
"""
import sys


def source(n, mode):
    lines = []
    for f in range(n):
        lines.append(f"function f{f}(): i64 {{")
        lines.append("  let s: i64 = 0;")
        lines.append(f'  const w = "word{f}";')
        lines.append("  for (let i: i64 = 0; i < 3; i++) {")
        for k in range(0, 10, 2):
            lines.append(f"    const c{k} = (x: i64) => x * {k + 2} + (w.length as i64) + i;")
            lines.append(f"    const c{k + 1} = (x: i64) => c{k}(x) + i + {k + 7};")
        lines.append("    s += " + " + ".join(f"c{k}(i)" for k in range(10)) + ";")
        lines.append("  }")
        lines.append("  return s;")
        lines.append("}")
    lines.append("function main() {")
    lines.append("  let t: i64 = 0;")
    for f in range(n):
        lines.append(f"  t += f{f}();" if mode == "sum" else f"  console.log(f{f}());")
    lines.append("  console.log(t);")
    lines.append("}")
    return "\n".join(lines) + "\n"


def main():
    n, mode, out = int(sys.argv[1]), sys.argv[2], sys.argv[3]
    with open(out, "w") as f:
        f.write(source(n, mode))


if __name__ == "__main__":
    main()
