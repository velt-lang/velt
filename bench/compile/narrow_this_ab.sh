#!/usr/bin/env bash
# Compile cost of two compilers, each with its own std, by instructions (cachegrind,
# VELT_THREADS=1, the velt process only: the linker and clang are not counted), for #4000's
# `&&` narrowing and #3805's `this` results: `velt check` and a debug build of
# tests/golden/m1/hello.velt and of the directory `bench/compile/scale/app.py 10000 <dir>`
# writes, and `velt check` of a generated program heavy in `&&` / `||` narrowing and methods
# declared `: this` (its source is written below).
#
#   bench/compile/narrow_this_ab.sh <base velt> <base std> <head velt> <head std> <work dir> <app10k dir>
#
# Prints `<row> base=<n> head=<n> change=<%>` lines. Needs valgrind.
set -euo pipefail
base=$1 base_std=$2 head=$3 head_std=$4 work=$5 app=$6
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$work"

count() { # <std> <command...>: the instructions of the command, its stdout dropped
  local std=$1 home
  shift
  home=$(mktemp -d "$work/home.XXXXXX")
  VELT_STD=$std VELT_HOME=$home VELT_BUILD_CACHE=off VELT_THREADS=1 \
    valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,
}

row() { # <name> <base count> <head count>
  awk -v n="$1" -v b="$2" -v h="$3" \
    'BEGIN { printf "%s base=%d head=%d change=%+.2f%%\n", n, b, h, (h - b) * 100 / b }'
}

# The narrowing-heavy program: 300 functions narrowing a union by `&&` and `||` chains, and
# 300 classes with methods declared `: this`.
heavy=$work/narrow_heavy.velt
{
  echo 'class A { a = 1; }'
  echo 'class B { b = 2; }'
  echo 'class C { c = 3; }'
  echo 'class D { d = 4; }'
  for i in $(seq 1 300); do
    echo "function f$i(x: A | B | C | D, y: string | number | null): number {"
    echo "  if (!(x instanceof A) && !(x instanceof B) && !(x instanceof C)) return x.d + $i;"
    echo "  if (y !== null && typeof y !== \"string\") return y + $i;"
    echo "  if (x instanceof A || x instanceof B) return x instanceof A ? x.a : x.b;"
    echo "  return x instanceof C ? x.c : 0;"
    echo "}"
    echo "class K$i {"
    echo "  n = $i;"
    echo "  step(): this { const r = this; r.n++; return r; }"
    echo "  twice(): this { const r = this; return r.step(); }"
    echo "}"
  done
  echo 'function main() {'
  echo '  let t = 0;'
  for i in $(seq 1 300); do
    echo "  t += f$i(new D(), 1) + new K$i().twice().n;"
  done
  echo '  console.log(t);'
  echo '}'
} > "$heavy"

hello=$root/tests/golden/m1/hello.velt
row "check hello" "$(count "$base_std" "$base" check "$hello")" "$(count "$head_std" "$head" check "$hello")"
row "debug hello" "$(count "$base_std" "$base" build "$hello" -o "$work/hello.dbase")" \
  "$(count "$head_std" "$head" build "$hello" -o "$work/hello.dhead")"
row "check app10k" "$(count "$base_std" "$base" check "$app/main.velt")" \
  "$(count "$head_std" "$head" check "$app/main.velt")"
row "debug app10k" "$(count "$base_std" "$base" build "$app/main.velt" -o "$work/app.dbase")" \
  "$(count "$head_std" "$head" build "$app/main.velt" -o "$work/app.dhead")"
row "check narrow_heavy" "$(count "$base_std" "$base" check "$heavy")" \
  "$(count "$head_std" "$head" check "$heavy")"
