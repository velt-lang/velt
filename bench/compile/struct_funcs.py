#!/usr/bin/env python3
"""What clang takes for a release build of n small struct functions, each called from one `main`
(velt_opt inlines them into it), as n doubles: seconds, the least of RUNS (default 3).

usage: VELT_STD=<std> struct_funcs.py <work dir> "<clang command>" <velt>...
  e.g. struct_funcs.py /tmp/w "zig cc -O3 -c -march=x86_64_v2" velt-main velt-head

The shapes: `vec3` (`a * k + b` of one literal), `mixed` (that, an eight-lane subtraction with
permuted lanes, a dot product and a 16-lane copy through a branch) and `literals` (`vec3` with a
new literal every 40 calls). A file clang is linear in takes twice the time for twice the n.
"""
import os
import subprocess
import sys
import time

SIZES = (2000, 4000, 8000)


def v8(i):
    return ", ".join(f"a{j}: a.a{j} - b.a{(j + i) % 8}" for j in range(8))


def source(shape, n):
    lines = ["struct V3 { x: f64; y: f64; z: f64; }"]
    lines.append("struct V8 { " + " ".join(f"a{i}: f64;" for i in range(8)) + " }")
    lines.append("struct V16 { " + " ".join(f"b{i}: f64;" for i in range(16)) + " }")
    calls = ["function main() {", "  let s = 0.0;"]
    if shape != "literals":
        calls.append("  const v: V3 = { x: 1.0, y: 2.0, z: 3.0 };")
        calls.append("  const w: V8 = { " + ", ".join(f"a{j}: {j}.5" for j in range(8)) + " };")
        calls.append("  const u: V16 = { " + ", ".join(f"b{j}: {j}.25" for j in range(16)) + " };")
    for i in range(n):
        kind = i % 4 if shape == "mixed" else 0
        v = "v"
        if shape == "literals":
            v = f"v{i // 40}"
            if i % 40 == 0:
                calls.append(f"  const {v}: V3 = {{ x: 1.0 + s, y: 2.0, z: 3.0 }};")
        if kind == 0:
            body = "x: a.x * k + b.x, y: a.y * k + b.y, z: a.z * k + b.z"
            lines.append(f"function f{i}(a: V3, b: V3, k: f64): V3 {{ return {{ {body} }}; }}")
            calls.append(f"  s += f{i}({v}, {v}, s).y;")
        elif kind == 1:
            lines.append(f"function f{i}(a: V8, b: V8): V8 {{ return {{ {v8(i)} }}; }}")
            calls.append(f"  s += f{i}(w, w).a3;")
        elif kind == 2:
            sums = f"c.x * b.x + c.y * b.y + c.z * b.z + {i}.0"
            lines.append(f"function f{i}(a: V3, b: V3): f64 {{ const c = a; return {sums}; }}")
            calls.append(f"  s += f{i}(v, v);")
        else:
            c = f"let c = a; if (s > {i % 7}) {{ c = {{ ...a, b{i % 16}: a.b0 + 1.0 }}; }}"
            ret = f"const d = c; return d.b{(i * 3) % 16};"
            lines.append(f"function f{i}(a: V16, s: i64): f64 {{ {c} {ret} }}")
            calls.append(f"  s += f{i}(u, {i % 9});")
    return "\n".join(lines + calls + ["  console.log(s);", "}"]) + "\n"


def main():
    work, clang, velts = sys.argv[1], sys.argv[2].split(), sys.argv[3:]
    runs = int(os.environ.get("RUNS", "3"))
    os.makedirs(work, exist_ok=True)
    for shape in ("vec3", "mixed", "literals"):
        for n in SIZES:
            src = os.path.join(work, f"{shape}{n}.velt")
            with open(src, "w") as f:
                f.write(source(shape, n))
            row = []
            for k, velt in enumerate(velts):
                ir = os.path.join(work, f"{shape}{n}-{k}.ll")
                with open(ir, "w") as f:
                    subprocess.run(
                        [velt, "build", "--release", "--emit", "llvm", src], stdout=f, check=True
                    )
                best = None
                for r in range(runs):
                    # A macro of its own per run: `zig cc` caches objects.
                    unique = f"-DRUN_{os.getpid()}_{shape}_{n}_{k}_{r}"
                    out = os.path.join(work, "out.o")
                    start = time.monotonic()
                    subprocess.run(
                        clang + [unique, ir, "-o", out], check=True, stderr=subprocess.DEVNULL
                    )
                    took = time.monotonic() - start
                    best = took if best is None else min(best, took)
                row.append(f"{best:.2f}")
            print(shape, n, *row, flush=True)


if __name__ == "__main__":
    main()
