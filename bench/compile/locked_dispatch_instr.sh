#!/usr/bin/env bash
# Instructions (cachegrind, one thread) two compilers execute checking, and lowering to VIR
# (`build --emit=vir`: no backend, no linker), hello, a generated 10,000-line application
# (scale/app.py), a program whose `with` callbacks call 200 interface and virtual methods, which
# the lock checks follow to their implementations (#4363), and one with 3,000 interface calls in
# plain functions beside one trivial `with` callback, which the checks need not resolve. Linux
# only (valgrind).
#
#   bench/compile/locked_dispatch_instr.sh BASE_TREE BASE_VELT HEAD_TREE HEAD_VELT [WORK]
#
# Each tree is a checkout whose std that side reads; each VELT a release `velt` built from it.
# Prints `<program> <check|vir> base=<n> head=<n> <change>`.
set -uo pipefail
base=$(cd "$1" && pwd) bvelt=$2 head=$(cd "$3" && pwd) hvelt=$4
work=${5:-$(mktemp -d)}
mkdir -p "$work"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$work/hello.velt"
python3 "$here/scale/app.py" 10000 "$work/app10k" > /dev/null
python3 - "$work/locked.velt" <<'EOF'
import sys
n = 200
src = ["class Item {\n  n: i64 = 0;\n}\n"]
for i in range(n):
    src.append(f"""interface I{i} {{
  touch(o: Item): void;
}}
class A{i} implements I{i} {{
  touch(o: Item) {{
    o.n += {i};
  }}
}}
class B{i} {{
  go(o: Item) {{
    o.n += 1;
  }}
}}
class C{i} extends B{i} {{
  override go(o: Item) {{
    o.n += 2;
  }}
}}
""")
src.append("function main() {\n  const m = shared(new Mutex<Item>(new Item()));\n")
for i in range(n):
    src.append(f"  const x{i}: I{i} = new A{i}();\n  const y{i}: B{i} = new C{i}();\n")
    src.append(f"  m.with((v) => {{\n    x{i}.touch(v);\n    y{i}.go(v);\n  }});\n")
src.append("  console.log(m.with((v) => v.n));\n}\n")
open(sys.argv[1], "w").write("".join(src))
EOF
python3 - "$work/outside.velt" <<'EOF'
import sys
n = 300
src = ["class Item {\n  n: i64 = 0;\n}\n"]
for i in range(n):
    src.append(f"interface I{i} {{\n  touch(o: Item): void;\n}}\n")
    for k in range(3):
        src.append(f"class A{i}_{k} implements I{i} {{\n  touch(o: Item) {{\n    o.n += {k};\n  }}\n}}\n")
    src.append(f"function use{i}(x: I{i}, o: Item) {{\n")
    src.extend("  x.touch(o);\n" for _ in range(10))
    src.append("}\n")
src.append("function main() {\n  const o = new Item();\n")
for i in range(n):
    src.append(f"  use{i}(new A{i}_{i % 3}(), o);\n")
src.append("  const m = shared(new Mutex<Item>(new Item()));\n")
src.append("  console.log(m.with((v) => v.n), o.n);\n}\n")
open(sys.argv[1], "w").write("".join(src))
EOF
ir() { # <tree> <velt> <dir> <check|vir> <file>
  local cmd=(check "$5")
  [ "$4" = vir ] && cmd=(build --emit=vir "$5")
  (cd "$3" && VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_STD="$1/std" valgrind --tool=cachegrind \
    --cache-sim=no --cachegrind-out-file=/dev/null "$2" "${cmd[@]}" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,)
}
for spec in hello::hello.velt:check hello::hello.velt:vir app10k:app10k:main.velt:check \
            app10k:app10k:main.velt:vir locked::locked.velt:check locked::locked.velt:vir \
            outside::outside.velt:check outside::outside.velt:vir; do
  IFS=: read -r name dir file mode <<< "$spec"
  b=$(ir "$base" "$bvelt" "$work/$dir" "$mode" "$file")
  h=$(ir "$head" "$hvelt" "$work/$dir" "$mode" "$file")
  awk -v n="$name" -v m="$mode" -v b="$b" -v h="$h" \
    'BEGIN { printf "%-8s %-6s base=%s head=%s %+.3f%%\n", n, m, b, h, (b > 0 ? 100 * (h - b) / b : 0) }'
done
