#!/usr/bin/env bash
# Instructions (cachegrind, one thread) two compilers execute checking, and lowering to VIR
# (`build --emit=vir`: no backend, no linker), hello, a generated 10,000-line application
# (scale/app.py) and the rows of #4003 #3992 #4011: a program of 300 functions converting an
# `any` to a `Record<string, unknown>` (views), copying objects with optional fields into
# `unknown` fields, and widening `Promise<number>` to `Promise<number | string>`. Linux only
# (valgrind).
#
#   bench/compile/ts_compat_batch7_instr.sh BASE_TREE HEAD_TREE [WORK]
#
# Each tree is a checkout with its release compiler built (`cargo build --release -p veltc
# --bin velt`, in <tree>/target); each side reads its own std. Prints
# `<program> <check|vir> base=<n> head=<n> <change>`. `shapes` is what both compilers accept
# (records of `any`, a copy to fewer fields, promises of one type); `shapes_new` has the shapes only
# this change accepts, so a base compiler has no row for it.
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
rec, opt, prom = ("unknown", "?", "number | string") if new else ("any", "", "number")
field = f"inner{opt}: unknown; " if new else ""
src = []
for i in range(n):
    src.append(f"""type S{i} = {{ inner{opt}: {{ deep: string }}; k: number }};
function f{i}(x: any): number {{
  const r = x as Record<string, {rec}>;
  r.k = {i};
  const s: S{i} = {{ inner: {{ deep: "d" }}, k: {i} }};
  const l: {{ {field}k: number }} = s;
  return l.k + (x.k as number);
}}
async function a{i}(): Promise<number> {{
  return {i};
}}
async function w{i}(): Promise<{prom}> {{
  const p: Promise<{prom}> = a{i}();
  return await p;
}}
""")
src.append("class Box { k = 0; }\nasync function main() {\n  let s = 0;\n")
for i in range(n):
    src.append(f"  s += f{i}(new Box());\n  console.log(await w{i}());\n")
src.append("  console.log(s);\n}\nmain();\n")
open(out, "w").write("".join(src))
EOF
}
gen "$work/shapes.velt" 0
gen "$work/shapes_new.velt" 1
ir() { # <tree> <dir> <check|vir> <file>
  local cmd=(check "$4")
  [ "$3" = vir ] && cmd=(build --emit=vir "$4")
  (cd "$2" && VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_STD="$1/std" valgrind --tool=cachegrind \
    --cache-sim=no --cachegrind-out-file=/dev/null "$1/target/release/velt" "${cmd[@]}" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,)
}
for spec in hello::hello.velt:check hello::hello.velt:vir app10k:app10k:main.velt:check \
            app10k:app10k:main.velt:vir shapes::shapes.velt:check shapes::shapes.velt:vir \
            shapes_new::shapes_new.velt:check shapes_new::shapes_new.velt:vir; do
  IFS=: read -r name dir file mode <<< "$spec"
  b=$(ir "$base" "$work/$dir" "$mode" "$file") h=$(ir "$head" "$work/$dir" "$mode" "$file")
  awk -v n="$name" -v m="$mode" -v b="$b" -v h="$h" \
    'BEGIN { printf "%-12s %-6s base=%s head=%s %+.3f%%\n", n, m, b, h, (b > 0 ? 100 * (h - b) / b : 0) }'
done
