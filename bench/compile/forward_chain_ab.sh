#!/usr/bin/env bash
# `velt check` instructions of two compilers (cachegrind, VELT_THREADS=1, the velt process
# only) on programs full of forward closures (#4464; `body/forward_consts.rs`):
#
# - `chain<N>`: one block with a chain of N forward closures, `c_i` calling `c_{i+1}`, the last
#   one reading a `const` declared after them, with a statement between (as
#   bench/forward_const_chain.sh writes it);
# - `fns20x10`: 20 functions, each with 10 forward closures, one called in a `try` before the
#   `const` it reads, a typed array of them and an inline `sort`;
# - `pairs60`: 60 pairs of mutually recursive forward closures pushed into a typed array, one
#   called in a `try`, and a `sort`;
#
# then the programs given (a .velt file, or a directory: its main.velt).
#
#   bench/compile/forward_chain_ab.sh <base velt> <base std> <head velt> <head std> <work dir> [program...]
#
# Prints `check <row> base=<n> head=<n> change=<%>` lines. Needs valgrind.
set -euo pipefail
base=$1 base_std=$2 head=$3 head_std=$4 work=$5
shift 5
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
    'BEGIN { printf "check %s base=%d head=%d change=%+.2f%%\n", n, b, h, (h - b) * 100 / b }'
}

chain() { # <n>
  echo "function main(): void {"
  for ((i = 0; i < $1 - 1; i++)); do
    echo "  const c$i = (): number => c$((i + 1))() + 1;"
  done
  echo "  const c$(($1 - 1)) = (): number => k;"
  echo "  console.log(\"start\");"
  echo "  const k = 1;"
  echo "  console.log(c0());"
  echo "}"
  echo "main();"
}

fns() {
  for ((f = 0; f < 20; f++)); do
    echo "function f$f(): number {"
    echo "  const all: (() => number)[] = [];"
    for ((i = 0; i < 10; i++)); do
      echo "  const c$i = (): number => k$i + $i;"
      echo "  all.push(c$i);"
    done
    echo "  try { console.log(c0()); } catch (e) { console.log(\"early\"); }"
    for ((i = 0; i < 10; i++)); do
      echo "  const k$i = $i;"
    done
    echo "  const vals = all.map((g) => g());"
    echo "  vals.sort((a, b) => b - a);"
    echo "  return vals[0];"
    echo "}"
  done
  echo "function main(): void {"
  for ((f = 0; f < 20; f++)); do
    echo "  console.log(f$f());"
  done
  echo "}"
  echo "main();"
}

pairs() {
  echo "function main(): void {"
  echo "  const all: ((n: number) => number)[] = [];"
  for ((i = 0; i < 60; i++)); do
    echo "  const even$i = (n: number): number => (n == 0 ? k : odd$i(n - 1));"
    echo "  all.push(even$i);"
    echo "  const odd$i = (n: number): number => (n == 0 ? 0 : even$i(n - 1));"
  done
  echo "  try { console.log(even0(2)); } catch (e) { console.log(\"early\"); }"
  echo "  const k = 1;"
  echo "  const vals = all.map((g) => g(4));"
  echo "  vals.sort((a, b) => a - b);"
  echo "  console.log(vals.length);"
  echo "}"
  echo "main();"
}

progs=()
for n in 200 400 800 1600; do
  chain "$n" > "$work/chain$n.velt"
  progs+=("$work/chain$n.velt")
done
fns > "$work/fns20x10.velt"
pairs > "$work/pairs60.velt"
progs+=("$work/fns20x10.velt" "$work/pairs60.velt" "$@")
for p in "${progs[@]}"; do
  src=$p
  [ -d "$p" ] && src=$p/main.velt
  name=$(basename "$p" .velt)
  row "$name" "$(count "$base_std" "$base" check "$src")" "$(count "$head_std" "$head" check "$src")"
done
