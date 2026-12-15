#!/usr/bin/env bash
# Instructions (cachegrind) of programs that allocate, base `velt` against head: `velt dev`'s JIT
# host compiling and running them (no build cache, so Cranelift compiles the allocator's hooks
# too), and their debug executables (run instructions and size), linked with the runtime library
# beside each `velt`. Linux only.
#
#   alloc_rows.sh BASE_VELT HEAD_VELT STD WORK
#
# Programs: hello (the start alone), 300,000 objects, 100,000 growing arrays, 100,000 strings.
# Prints a Markdown table, and a line when the two sides' outputs differ.
set -uo pipefail
BASE=$(realpath "$1")
HEAD=$(realpath "$2")
export VELT_STD=$(realpath "$3")
W=$4
mkdir -p "$W"
cd "$W" || exit 1
export VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_PREBUILT_HOOKS=0
cat > objs.velt <<'E'
class P {
  next: P | null = null;
  constructor(public x: number, public y: number) {}
}
function main() {
  let sum = 0;
  for (let r = 0; r < 3; r++) {
    let head: P | null = null;
    for (let i = 0; i < 100000; i++) {
      const p = new P(i, r);
      p.next = i % 100 == 0 ? null : head;
      head = p;
      sum += p.x;
    }
  }
  console.log(sum);
}
E
cat > arrs.velt <<'E'
function main() {
  let sum = 0;
  for (let i = 0; i < 100000; i++) {
    const a: number[] = [];
    for (let j = 0; j < 12; j++) a.push(i + j);
    const b = a.map((x) => x * 2);
    sum += b.length + b[3];
  }
  console.log(sum);
}
E
cat > strs.velt <<'E'
function main() {
  let n = 0;
  const parts: string[] = [];
  for (let i = 0; i < 100000; i++) {
    const s = "item number " + i + " of the list";
    n += s.length;
    if (i % 10 == 0) parts.push(s.toUpperCase());
  }
  console.log(n, parts.join(",").length);
}
E
printf 'function main() {\n  console.log("hi");\n}\n' > hello.velt
# The instructions of a command, its output in `$1`.out.
ir() {
  local f=$1
  shift
  timeout 1800 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" \
    >"$f.out" 2>"$f"
  grep -oP 'I\s+refs:\s+\K[\d,]+' "$f" | tr -d ,
}
row() {
  awk -v n="$1" -v a="$2" -v b="$3" \
    'BEGIN { printf "| %s | %s | %s | %+.2f%% |\n", n, a, b, (b - a) * 100 / a }'
}
declare -A R
PROGS="hello objs arrs strs"
for s in base head; do
  V=$BASE
  [ $s = head ] && V=$HEAD
  for p in $PROGS; do
    R[dev_${p}_$s]=$(ir "dev.$p.$s" "$V" dev --host "$p.velt")
    cmp -s "dev.$p.base.out" "dev.$p.$s.out" || echo "OUTPUT DIFFERS: $p"
    VELT_SUPPORT_LIB=$(dirname "$V")/libvelt_support.a "$V" build "$p.velt" -o "$p.$s" >"build.$p.$s" 2>&1 ||
      cat "build.$p.$s"
    R[run_${p}_$s]=$(ir "run.$p.$s" "./$p.$s")
    R[size_${p}_$s]=$(stat -c %s "$p.$s")
  done
done
printf '| row | base | head | change |\n|---|---:|---:|---:|\n'
for p in $PROGS; do
  for k in dev run size; do
    row "$k $p" "${R[${k}_${p}_base]}" "${R[${k}_${p}_head]}"
  done
done
