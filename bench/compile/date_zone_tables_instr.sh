#!/usr/bin/env bash
# Instructions (cachegrind, one thread, the build caches off) of the `velt` process for
# `velt build --release` at two trees, each compiler reading its own std, and the size of what it
# writes (#4204: `Date`'s zone names in programs that make no `Date`). Rows: the golden of the
# issue, hello, the generated 10,000-line application, the sigx-ssr example's server, and two
# programs that make a `Date` (one holding it as `any`). Build both trees' release `velt` and
# release runtime library first (`cargo build --release -p veltc --bin velt`, `cargo build
# --release -p velt_rt -p velt_rt_shared`). Linux only (valgrind); the linker is not counted.
# `MODE=debug` measures `velt build` (a debug build of each program) instead.
#
#   bench/compile/date_zone_tables_instr.sh BASE_TREE BASE_VELT HEAD_TREE HEAD_VELT [WORK]
set -uo pipefail
bt=$(cd "$1" && pwd) bv=$2 ht=$(cd "$3" && pwd) hv=$4
w=${5:-$(mktemp -d)}
release=--release
[ "${MODE:-release}" = debug ] && release=
mkdir -p "$w"
here=$(cd "$(dirname "$0")" && pwd)
printf 'console.log("hello");\n' > "$w/hello.velt"
[ -f "$w/app10k/main.velt" ] || python3 "$here/scale/app.py" 10000 "$w/app10k" > /dev/null
# The sigx app as `pnpm install` lays it out: node_modules/@sigx/velt is the package beside it,
# and its own path dependency resolves from there to the repository's packages/.
s="$w/sigx/examples/apps/sigx-ssr"
if [ ! -d "$s" ]; then
  mkdir -p "$w/sigx/examples/apps"
  cp -r "$ht/examples/apps/sigx-ssr" "$w/sigx/examples/apps/"
  cp -r "$ht/packages" "$w/sigx/"
  mkdir -p "$s/app/node_modules/@sigx"
  ln -sfn ../../../sigx-velt "$s/app/node_modules/@sigx/velt"
  ln -sfn ../../../packages "$s/packages"
fi
instr() { # <velt> <tree> <dir> <out> <args...>
  local v=$1 t=$2 d=$3 o=$4
  shift 4
  (cd "$d" && VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off VELT_STD="$t/std" \
    valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    "$v" build $release -o "$o" "$@" 2>&1 >/dev/null | sed -n 's/.*I *refs: *//p' | tr -d ,)
}
row() { # <name> <dir> <args...>
  local n=$1 d=$2
  shift 2
  local b h
  b=$(instr "$bv" "$bt" "$d" "$w/out-base" "$@")
  h=$(instr "$hv" "$ht" "$d" "$w/out-head" "$@")
  awk -v n="$n" -v b="$b" -v h="$h" -v bs="$(stat -c %s "$w/out-base")" \
    -v hs="$(stat -c %s "$w/out-head")" \
    'BEGIN { printf "| %s | %d | %d | %+.2f%% | %d | %d | %+d |\n", n, b, h, (h - b) * 100 / b, bs, hs, hs - bs }'
}
echo "| program | base instructions | head instructions | delta | base bytes | head bytes | delta |"
echo "|---|---|---|---|---|---|---|"
row "golden std/array_flat_map_reduce" "$ht/tests/golden/std" array_flat_map_reduce.velt
row "hello" "$w" hello.velt
row "app10k" "$w/app10k" main.velt
row "sigx-ssr server" "$s/app"
row "golden std/date_subclass_text (Date)" "$ht/tests/golden/std" date_subclass_text.velt
row "golden std/date_any_primitive (Date as any)" "$ht/tests/golden/std" date_any_primitive.velt
