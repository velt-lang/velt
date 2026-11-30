#!/usr/bin/env bash
# Instructions (cachegrind, one thread) two compilers execute checking, and lowering to VIR
# (`build --emit=vir`: no backend, no linker), hello, a generated 10,000-line application
# (scale/app.py) and the rows of #4025: 300 generic functions over type parameters bounded by
# primitives. Linux only (valgrind).
#
#   bench/compile/primitive_bound_instr.sh BASE_TREE HEAD_TREE [WORK]
#
# Each tree is a checkout with its release compiler built (`cargo build --release -p veltc
# --bin velt`, in <tree>/target); each side reads its own std. Prints
# `<program> <check|vir> base=<n> head=<n> <change>`. `bounds` is what both compilers accept
# (values of the parameters passed on and compared); `bounds_new` calls the bounds' methods and
# operators, which only this change accepts, so a base compiler has no row for it.
set -uo pipefail
base=$(cd "$1" && pwd) head=$(cd "$2" && pwd)
work=${3:-$(mktemp -d)}
mkdir -p "$work"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$work/hello.velt"
python3 "$here/scale/app.py" 10000 "$work/app10k" > /dev/null
gen() { # <out> <new: 1|0>
  python3 - "$1" "$2" <<'EOF'
import sys
out, new = sys.argv[1], sys.argv[2] == "1"
n = 300
src = []
for i in range(n):
    if new:
        num = f"return x.toFixed(1) + (x + {i}) + (-x < 0);"
        text = f"return s.toUpperCase() + s.length;"
    else:
        num = f"return String(x === y) + {i};"
        text = f"return String(s === t);"
    src.append(f"""function n{i}<T extends number>(x: T, y: T): string {{
  {num}
}}
function s{i}<T extends string>(s: T, t: T): string {{
  {text}
}}
""")
src.append("function main() {\n  let all = \"\";\n")
for i in range(n):
    src.append(f"  all += n{i}({i}, 1) + s{i}(\"v{i}\", \"w\");\n")
src.append("  console.log(all.length);\n}\n")
open(out, "w").write("".join(src))
EOF
}
gen "$work/bounds.velt" 0
gen "$work/bounds_new.velt" 1
ir() { # <tree> <dir> <check|vir> <file>
  local cmd=(check "$4")
  [ "$3" = vir ] && cmd=(build --emit=vir "$4")
  (cd "$2" && VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_STD="$1/std" valgrind --tool=cachegrind \
    --cache-sim=no --cachegrind-out-file=/dev/null "$1/target/release/velt" "${cmd[@]}" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,)
}
for spec in hello::hello.velt:check hello::hello.velt:vir app10k:app10k:main.velt:check \
            app10k:app10k:main.velt:vir bounds::bounds.velt:check bounds::bounds.velt:vir \
            bounds_new::bounds_new.velt:check bounds_new::bounds_new.velt:vir; do
  IFS=: read -r name dir file mode <<< "$spec"
  b=$(ir "$base" "$work/$dir" "$mode" "$file") h=$(ir "$head" "$work/$dir" "$mode" "$file")
  awk -v n="$name" -v m="$mode" -v b="$b" -v h="$h" \
    'BEGIN { printf "%-12s %-6s base=%s head=%s %+.3f%%\n", n, m, b, h, (b > 0 ? 100 * (h - b) / b : 0) }'
done
