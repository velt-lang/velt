#!/usr/bin/env bash
# Instructions (cachegrind, one thread) of the `velt` process for the rows of #4021 item 1:
# hello and a generated 10,000-line application built (debug, --release) and lowered to VIR,
# with two compilers each reading its own std. Linux only (valgrind).
#
#   bench/compile/module_const_fn_instr.sh BASE_TREE BASE_VELT HEAD_TREE HEAD_VELT [WORK]
set -uo pipefail
bt=$(cd "$1" && pwd) bv=$2 ht=$(cd "$3" && pwd) hv=$4
w=${5:-$(mktemp -d)}
mkdir -p "$w"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$w/hello.velt"
python3 "$here/scale/app.py" 10000 "$w/app10k" > /dev/null
instr() { # <velt> <tree> <dir> <args...>
  local v=$1 t=$2 d=$3
  shift 3
  (cd "$d" && VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off VELT_STD="$t/std" \
    valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$v" "$@" 2>&1 \
    >/dev/null | sed -n 's/.*I *refs: *//p' | tr -d ,)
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
row "hello --emit=vir" "$(instr "$bv" "$bt" "$w" build --emit=vir hello.velt)" \
  "$(instr "$hv" "$ht" "$w" build --emit=vir hello.velt)"
row "app10k --emit=vir" "$(instr "$bv" "$bt" "$w/app10k" build --emit=vir main.velt)" \
  "$(instr "$hv" "$ht" "$w/app10k" build --emit=vir main.velt)"
