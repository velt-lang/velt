#!/usr/bin/env bash
# Instructions (cachegrind, one thread) for the rows of #4202 (a typed array held as `any` lists
# its elements): the `velt` process building hello and a generated 10,000-line application
# (debug, --release), and the --release program of `deepEqual` on typed arrays held as `any` and
# of `JSON.stringify` of one, and the same of an object holding no typed array (which must stay
# flat), with two compilers each reading its own std. Linux only (valgrind).
#
#   bench/compile/typed_reflect_instr.sh BASE_TREE BASE_VELT HEAD_TREE HEAD_VELT [WORK]
set -uo pipefail
bt=$(cd "$1" && pwd) bv=$2 ht=$(cd "$3" && pwd) hv=$4
w=${5:-$(mktemp -d)}
mkdir -p "$w"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$w/hello.velt"
python3 "$here/scale/app.py" 10000 "$w/app10k" > /dev/null
cat > "$w/reflect.velt" <<'VELT'
function main() {
  const a: any = new Uint8Array(64);
  const b: any = new Uint8Array(64);
  const f: any = new Float64Array([1.5, 2.5, 3.5, 4.5]);
  let same = 0;
  let text = 0;
  for (let i = 0; i < 20000; i++) {
    if (deepEqual(a, b)) {
      same++;
    }
    text += JSON.stringify(f).length;
  }
  console.log(same, text);
}
VELT
cat > "$w/reflect_plain.velt" <<'VELT'
function main() {
  const a: any = { x: 1, y: "two", z: [3, 4], m: new Map<string, number>([["k", 5]]) };
  const b: any = { x: 1, y: "two", z: [3, 4], m: new Map<string, number>([["k", 5]]) };
  let same = 0;
  let text = 0;
  for (let i = 0; i < 20000; i++) {
    if (deepEqual(a, b)) {
      same++;
    }
    text += JSON.stringify(a).length;
  }
  console.log(same, text);
}
VELT
instr() { # <velt> <tree> <dir> <args...>
  local v=$1 t=$2 d=$3
  shift 3
  (cd "$d" && VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off VELT_STD="$t/std" \
    valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$v" "$@" 2>&1 \
    >/dev/null | sed -n 's/.*I *refs: *//p' | tr -d ,)
}
run_instr() { # <program>
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$1" 2>&1 \
    >/dev/null | sed -n 's/.*I *refs: *//p' | tr -d ,
}
row() {
  awk -v n="$1" -v b="$2" -v h="$3" 'BEGIN { printf "%-28s %14d %14d %+7.2f%%\n", n, b, h, (h - b) * 100 / b }'
}
for m in "" --release; do
  row "hello build $m" "$(instr "$bv" "$bt" "$w" build $m hello.velt -o hb)" \
    "$(instr "$hv" "$ht" "$w" build $m hello.velt -o hh)"
  row "app10k build $m" "$(instr "$bv" "$bt" "$w/app10k" build $m main.velt -o ab)" \
    "$(instr "$hv" "$ht" "$w/app10k" build $m main.velt -o ah)"
done
row "reflect build --release" "$(instr "$bv" "$bt" "$w" build --release reflect.velt -o rb)" \
  "$(instr "$hv" "$ht" "$w" build --release reflect.velt -o rh)"
echo "reflect base: $("$w/rb")  head: $("$w/rh")"
row "reflect run --release" "$(run_instr "$w/rb")" "$(run_instr "$w/rh")"
row "reflect_plain build --release" "$(instr "$bv" "$bt" "$w" build --release reflect_plain.velt -o pb)" \
  "$(instr "$hv" "$ht" "$w" build --release reflect_plain.velt -o ph)"
echo "reflect_plain base: $("$w/pb")  head: $("$w/ph")"
row "reflect_plain run --release" "$(run_instr "$w/pb")" "$(run_instr "$w/ph")"
