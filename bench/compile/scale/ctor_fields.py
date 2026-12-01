#!/usr/bin/env python3
"""Generate the constructor-fields program of the build rows (#4082): N classes whose
constructors call a method on `this` before assigning their `Box`, `Map` and function fields
(after a branch), then run `??=` / `||=` on every field; each class is constructed 200 times and
read through `sum()`. Every read of those fields is slot-tested (`Program::unset_fields`), the
worst case of that rule.

    ctor_fields.py [classes] > ctor300.velt

The default is 300 classes. The output prints `18150000` (300 classes), as Node does.
"""

import sys


def main() -> None:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 300
    out = ["class Box { v: number; constructor(v: number) { this.v = v; } }"]
    for i in range(n):
        out.append(f"""class C{i} {{
  b: Box;
  m: Map<string, number>;
  f: () => number;
  n: number;
  s: string;
  constructor(c: boolean) {{
    this.n = {i};
    this.s = "s";
    if (c) {{
      this.b = new Box({i});
      this.m = new Map();
      this.f = () => {i};
    }}
    this.touch();
    this.b ??= new Box(1);
    this.m ||= new Map();
    this.f ??= () => 2;
    this.n ||= 3;
    this.s ??= "t";
  }}
  touch(): void {{ this.n += 1; }}
  sum(): number {{ return this.b.v + this.m.size + this.f() + this.n + this.s.length; }}
}}""")
    out.append("function main(): void {\n  let t = 0;\n  for (let k = 0; k < 200; k++) {")
    for i in range(n):
        out.append(f"    t += new C{i}(k % 2 == 0).sum();")
    out.append("  }\n  console.log(t);\n}\nmain();")
    print("\n".join(out))


if __name__ == "__main__":
    main()
