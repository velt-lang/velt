#!/usr/bin/env bash
# The release LLVM IR of a set of programs from two compilers, compared, and the instructions each
# compiler retires on them summed (#4182: a change to the LLVM backend that must keep its output).
#
#   llvm_ir_ab.sh BASE_VELT HEAD_VELT STD LIST
#
# LIST holds one program per line, relative to the repository (`opt_vir_ab.list` beside this
# script is the usual one); a program neither compiler builds is left out. Instructions are
# velt's own (`/usr/bin/time -l` on macOS, `-v` on Linux: children are not counted); clang
# does not run (`--emit llvm`).
set -uo pipefail
BASE=$1
HEAD=$2
export VELT_STD=$3 VELT_BUILD_CACHE=off
LIST=$4
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
case $(uname) in Darwin) TIME=(-l) ;; *) TIME=(-v) ;; esac
instr() { awk '/instructions retired/ {print $1} /Instructions/ {print $NF}' "$1" | head -1; }
sb=0 sh=0 n=0 d=0
while read -r f; do
  [ -n "$f" ] || continue
  /usr/bin/time "${TIME[@]}" "$BASE" build --release --emit llvm "$ROOT/$f" >"$W/base.ll" 2>"$W/base.err"
  /usr/bin/time "${TIME[@]}" "$HEAD" build --release --emit llvm "$ROOT/$f" >"$W/head.ll" 2>"$W/head.err"
  [ -s "$W/base.ll" ] || continue
  n=$((n + 1))
  cmp -s "$W/base.ll" "$W/head.ll" || { d=$((d + 1)); echo "differs: $f"; }
  sb=$((sb + $(instr "$W/base.err"))) sh=$((sh + $(instr "$W/head.err")))
done <"$LIST"
echo "programs $n, IR differs in $d; instructions base $sb, head $sh ($(echo "scale=2; 100 * ($sh - $sb) / $sb" | bc)%)"
