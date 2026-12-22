#!/usr/bin/env bash
# Instructions (cachegrind) for the rows of the stdout writer's thread list
# (std/lang/hooks/stdout_threads.velt, which an uncaught error on a C library's thread writes out),
# base against head. Linux only.
#
#   bench/compile/stdout_threads_instr.sh BASE_TREE BASE_VELT HEAD_TREE HEAD_VELT [WORK]
#
# - compile: `velt check`, `velt build` and `velt build --release` of m1/hello,
#   examples/http_hello, examples/todo_api and a generated 10,000-line application, velt's own
#   instructions (cachegrind doesn't follow clang or the linker), VELT_THREADS=1, the build cache
#   off;
# - run: release builds of hello, of bench/stdout_lines.velt (100,000 `console.log` lines) to a
#   file and to a pipe, of 8 tasks printing 10,000 lines each (the slow paths `own` and `done`
#   take at every publish) at 1 and 4 workers, and of app10k; and hello's release program's size,
#   stripped.
#
# Each side reads its own std (<tree>/std), runtime (next to its velt; build its release runtime
# library first) and an empty VELT_HOME of its own, warmed by one build of each kind first. Prints
# `<row> base=<n> head=<n> <change>`.
set -uo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
base=$(cd "$1" && pwd) bv=$2 head=$(cd "$3" && pwd) hv=$4
work=${5:-$(mktemp -d)}
mkdir -p "$work/home-base" "$work/home-head" "$work/out"
here=$(cd "$(dirname "$0")" && pwd)
cp "$here/../../tests/golden/m1/hello.velt" "$work/hello.velt"
cp "$here/../stdout_lines.velt" "$work/lines.velt"
cat > "$work/tasks.velt" <<'EOF'
// 8 tasks printing 10,000 lines each: each publish of a task's buffer takes the thread list's
// slow paths (std/lang/hooks/stdout_buffer.velt, `own` and `done`).
async function printer(id: number): Promise<void> {
  for (let i = 0; i < 10000; i++) {
    console.log("task", id, "line", i);
    if (i % 100 === 0) {
      await yieldNow();
    }
  }
}

async function main(): Promise<void> {
  const ts: Promise<void>[] = [];
  for (let id = 0; id < 8; id++) {
    ts.push(spawn(printer(id)));
  }
  for (const t of ts) {
    await t;
  }
}
EOF
[ -f "$work/app10k/main.velt" ] || python3 "$here/scale/app.py" 10000 "$work/app10k" > /dev/null
side_env() { # <side>: the side's velt, tree and home
  if [ "$1" = base ]; then v=$bv t=$base; else v=$hv t=$head; fi
  home="$work/home-$1"
}
instr() { # <side> <dir> <args...>: velt's own instructions
  local s=$1 d=$2
  shift 2
  side_env "$s"
  (cd "$d" && VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_HOME="$home" VELT_STD="$t/std" \
    valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$v" "$@" 2>&1 >/dev/null |
    sed -n 's/.*I *refs: *//p' | tr -d ,)
}
run() { # <threads> <exe> <stdout: file|pipe>: the program's instructions, or "fails"
  local th=$1 exe=$2 to=$3 out code
  if [ "$to" = pipe ]; then
    out=$( { VELT_THREADS=$th valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$exe" | cat > /dev/null; } 2>&1)
  else
    out=$(VELT_THREADS=$th valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$exe" 2>&1 > "$work/out/stdout")
  fi
  VELT_THREADS=$th "$exe" > /dev/null 2>&1
  code=$?
  [ "$code" = 0 ] || { echo "fails($code)"; return; }
  echo "$out" | sed -n 's/.*I *refs: *//p' | tr -d ,
}
row() { # <name> <base n> <head n>
  if [[ $2 =~ ^[0-9]+$ && $3 =~ ^[0-9]+$ ]]; then
    awk -v n="$1" -v b="$2" -v h="$3" 'BEGIN { printf "%s base=%d head=%d %+.3f%%\n", n, b, h, (h - b) * 100 / b }'
  else
    echo "$1 base=$2 head=$3"
  fi
}
for s in base head; do
  side_env "$s"
  for f in --release ""; do
    # shellcheck disable=SC2086
    (cd "$work" && VELT_BUILD_CACHE=off VELT_HOME="$home" VELT_STD="$t/std" "$v" build $f hello.velt -o "$work/out/warm" > /dev/null 2>&1)
  done
done
# name, directory, file (each side's own tree for the examples)
progs="hello:WORK:hello.velt http_hello:TREE/examples:http_hello.velt todo_api:TREE/examples:todo_api.velt app10k:WORK/app10k:main.velt"
for m in check build "build --release"; do
  for p in $progs; do
    IFS=: read -r name dir file <<< "$p"
    n=()
    for s in base head; do
      side_env "$s"
      d=${dir/WORK/$work}
      d=${d/TREE/$t}
      o=""
      [ "$m" != check ] && o="-o $work/out/$name.$s"
      # shellcheck disable=SC2086
      n+=("$(instr "$s" "$d" $m "$file" $o)")
    done
    row "$name $m (velt only)" "${n[0]}" "${n[1]}"
  done
done
for p in hello lines tasks app10k; do
  src="$work/$p.velt" dir="$work"
  [ $p = app10k ] && src="$work/app10k/main.velt" dir="$work/app10k"
  for s in base head; do
    side_env "$s"
    (cd "$dir" && VELT_BUILD_CACHE=off VELT_HOME="$home" VELT_STD="$t/std" "$v" build --release "$src" -o "$work/out/$p.rel.$s" > /dev/null 2>&1)
  done
  cases="1:file"
  [ $p = lines ] && cases="1:file 1:pipe"
  [ $p = tasks ] && cases="1:file 4:file"
  for c in $cases; do
    IFS=: read -r th to <<< "$c"
    b=$([ -x "$work/out/$p.rel.base" ] && run "$th" "$work/out/$p.rel.base" "$to" || echo "no build")
    h=$([ -x "$work/out/$p.rel.head" ] && run "$th" "$work/out/$p.rel.head" "$to" || echo "no build")
    row "$p run, $th worker(s), stdout to a $to" "$b" "$h"
  done
done
for s in base head; do
  strip -o "$work/out/hello.stripped.$s" "$work/out/hello.rel.$s" 2>/dev/null
done
row "hello release bytes, stripped" "$(stat -c %s "$work/out/hello.stripped.base" 2>/dev/null || echo none)" \
  "$(stat -c %s "$work/out/hello.stripped.head" 2>/dev/null || echo none)"
