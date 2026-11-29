#!/usr/bin/env bash
# Instructions (cachegrind, one thread) for the rows of #3902 (`using` dispose errors): the `velt`
# process building hello and a generated 10,000-line application (debug, --release), and the
# --release program of a loop of a million `using` declarations whose hooks do not throw (a
# class without and one with subclasses), with two compilers each reading its own std. Linux
# only (valgrind).
#
#   bench/compile/using_dispose_instr.sh BASE_TREE BASE_VELT HEAD_TREE HEAD_VELT [WORK]
set -uo pipefail
bt=$(cd "$1" && pwd) bv=$2 ht=$(cd "$3" && pwd) hv=$4
w=${5:-$(mktemp -d)}
mkdir -p "$w"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$w/hello.velt"
python3 "$here/scale/app.py" 10000 "$w/app10k" > /dev/null
cat > "$w/using_loop.velt" <<'EOF'
let closed = 0;
class Res {
  id: number;
  constructor(id: number) {
    this.id = id;
  }
  [Symbol.dispose]() {
    closed += this.id;
  }
}
class Base {
  [Symbol.dispose]() {
    closed += 1;
  }
}
class Sub extends Base {
  override [Symbol.dispose]() {
    closed += 2;
  }
}
function one(i: number): number {
  using r = new Res(i);
  return r.id;
}
function two(i: number): number {
  using b: Base = i % 2 == 0 ? new Sub() : new Base();
  return i;
}
function main() {
  let sum = 0;
  for (let i = 0; i < 1000000; i++) {
    sum += one(i) + two(i);
  }
  console.log(sum, closed);
}
EOF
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
(cd "$w" && VELT_STD="$bt/std" "$bv" build --release using_loop.velt -o ub > /dev/null 2>&1)
(cd "$w" && VELT_STD="$ht/std" "$hv" build --release using_loop.velt -o uh > /dev/null 2>&1)
echo "using_loop base: $("$w/ub")  head: $("$w/uh")"
row "using_loop run --release" "$(run_instr "$w/ub")" "$(run_instr "$w/uh")"
# The same objects dropped without `using` (using_drop_loops.velt): must stay flat.
cp "$here/using_drop_loops.velt" "$w/drop_loop.velt"
(cd "$w" && VELT_STD="$bt/std" "$bv" build --release drop_loop.velt -o db > /dev/null 2>&1)
(cd "$w" && VELT_STD="$ht/std" "$hv" build --release drop_loop.velt -o dh > /dev/null 2>&1)
echo "drop_loop base: $("$w/db")  head: $("$w/dh")"
row "drop_loop run --release" "$(run_instr "$w/db")" "$(run_instr "$w/dh")"
