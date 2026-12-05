#!/usr/bin/env bash
# Instructions (cachegrind, one thread) for the rows of #2196 G2 (the top-level `await` mark and
# the cell checks out of the native runtime): two compilers checking, lowering to VIR and building
# hello and a generated 10,000-line application (velt's own instructions: cachegrind doesn't
# follow the linker), the debug programs that use captured cells (closures_cell_*: debug builds
# report cells, release builds don't) and a top-level `await` program run, and the sizes of the
# programs built. Linux only.
#
#   bench/compile/tla_cells_instr.sh BASE_TREE BASE_VELT HEAD_TREE HEAD_VELT [WORK]
#
# Each side reads its own std (<tree>/std) and runtime (next to its velt). Prints
# `<row> base=<n> head=<n> <change>`.
set -uo pipefail
base=$(cd "$1" && pwd) bv=$2 head=$(cd "$3" && pwd) hv=$4
work=${5:-$(mktemp -d)}
mkdir -p "$work"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$work/hello.velt"
printf 'const a = await Promise.resolve(1);\nawait new Promise<void>((r) => setTimeout(r, 1));\nconsole.log(a);\n' > "$work/tla.velt"
python3 "$here/scale/app.py" 10000 "$work/app10k" > /dev/null
cp "$here/../closures_cell_counter.velt" "$here/../closures_cell_arg.velt" "$work/"
instr() { # <velt> <tree> <dir> <args...>: velt's own instructions
  local v=$1 t=$2 d=$3
  shift 3
  # A build whose output is newer than its sources does nothing: each side builds afresh.
  rm -f "$d/out.dbg" "$d/out.rel"
  (cd "$d" && VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_STD="$t/std" valgrind --tool=cachegrind \
    --cache-sim=no --cachegrind-out-file=/dev/null "$v" "$@" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,)
}
run() { # <exe>: the program's instructions, or "fails" when it does not end well
  local out
  out=$(VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$1" 2>&1 >/dev/null)
  echo "$out" | grep -q 'I *refs' && ! "$1" > /dev/null 2>&1 && { echo fails; return; }
  echo "$out" | sed -n 's/.*I *refs: *//p' | tr -d ,
}
row() { # <name> <base n> <head n>
  if [[ $2 =~ ^[0-9]+$ && $3 =~ ^[0-9]+$ ]]; then
    awk -v n="$1" -v b="$2" -v h="$3" 'BEGIN { printf "%s base=%d head=%d %+.2f%%\n", n, b, h, (h - b) * 100 / b }'
  else
    echo "$1 base=$2 head=$3"
  fi
}
for m in check "build --emit=vir" "build -o out.dbg" "build --release -o out.rel"; do
  # shellcheck disable=SC2086
  row "hello $m (velt only)" "$(instr "$bv" "$base" "$work" $m hello.velt)" \
    "$(instr "$hv" "$head" "$work" $m hello.velt)"
  # shellcheck disable=SC2086
  row "app10k $m (velt only)" "$(instr "$bv" "$base" "$work/app10k" $m main.velt)" \
    "$(instr "$hv" "$head" "$work/app10k" $m main.velt)"
done
for p in hello tla closures_cell_counter closures_cell_arg; do
  for mode in debug release; do
    for side in base head; do
      if [ $side = base ]; then v=$bv t=$base; else v=$hv t=$head; fi
      flag=$([ $mode = release ] && echo --release)
      # shellcheck disable=SC2086
      (cd "$work" && VELT_STD="$t/std" "$v" build $flag "$p.velt" -o "$p.$mode.$side" > /dev/null 2>&1)
    done
    b=$([ -x "$work/$p.$mode.base" ] && run "$work/$p.$mode.base" || echo "no build")
    h=$([ -x "$work/$p.$mode.head" ] && run "$work/$p.$mode.head" || echo "no build")
    row "$p $mode run" "$b" "$h"
    b=$(stat -c %s "$work/$p.$mode.base" 2>/dev/null || echo "no build")
    h=$(stat -c %s "$work/$p.$mode.head" 2>/dev/null || echo "no build")
    row "$p $mode bytes" "$b" "$h"
  done
done
