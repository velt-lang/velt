#!/usr/bin/env bash
# The VIR two compilers make of every proxy and Reflect program (bench/proxy and the goldens
# whose names say proxy or reflect): `same` or `DIFF` per file. A change that should leave a
# program's code alone (a TypeError routed only where a catch of the function takes it, #3917)
# shows `same` for each program that has no such catch.
# Usage (from the repository root): bash bench/proxy/fault_vir_identity.sh <base-velt> <head-velt> <out-dir>
# Both read the std at $VELT_STD, or each its own: $BASE_STD and $HEAD_STD. Differing dumps are
# kept in <out-dir>.
set -uo pipefail
BV=$1; HV=$2; D=$3; mkdir -p "$D"
export VELT_BUILD_CACHE=off
files=$(ls bench/proxy/*.velt bench/proxy/*.ts tests/golden/*/*proxy*.velt tests/golden/*/*Proxy*.velt \
  tests/golden/*/*reflect*.velt 2>/dev/null | sort -u)
for f in $files; do
  n=$(echo "$f" | tr '/' '_')
  VELT_STD=${BASE_STD:-$VELT_STD} timeout 300 "$BV" build --emit vir "$f" > "$D/$n.base" 2>&1
  VELT_STD=${HEAD_STD:-$VELT_STD} timeout 300 "$HV" build --emit vir "$f" > "$D/$n.head" 2>&1
  if cmp -s "$D/$n.base" "$D/$n.head"; then
    echo "same $f"
    rm -f -- "$D/$n.base" "$D/$n.head"
  else
    echo "DIFF $f"
  fi
done
