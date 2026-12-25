#!/usr/bin/env bash
# Instructions (cachegrind) and times of element writes that may append, in code the optimizer
# copies only the rest of (velt_opt append_versions), for one or more built velts. #5895.
#
#   bench/append_rest/run.sh <label>=<velt binary>... 
#
# Each program is built by every velt with both backends. Prints `<program>_<backend> <label>
# instr=<n>`, then per row the best and the median of 15 runs, the velts taking turns (name the base
# twice, as `base=... noise=...`, to see the noise). Every velt reads this tree's std.
set -eu
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
. "$here/../pinned_zig.sh"
export VELT_STD="$here/../../std" VELT_BUILD_CACHE=off
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for p in tables called; do
  for be in llvm cranelift; do
    for arg in "$@"; do
      label=${arg%%=*}
      out="$work/${p}_${be}_$label"
      "${arg#*=}" build --release --backend "$be" "$here/$p.velt" -o "$out" 2>/dev/null >&2
      n=$(valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$out" 2>&1 >/dev/null |
        sed -n 's/.*I *refs: *//p' | tr -d ,)
      echo "${p}_$be $label instr=$n"
    done
    for _ in $(seq 15); do
      for arg in "$@"; do
        label=${arg%%=*}
        "$work/${p}_${be}_$label" | awk -v l="$label" -v p="${p}_$be" '
          / best / { n = $0; sub(/ +best .*/, "", n); gsub(/ /, "_", n)
                     sub(/.* best /, ""); print p "/" n, l, $1 }'
      done
    done | sort -k1,1 -k2,2 -k3,3n | awk '
      { k = $1 " " $2; if (k != last) { flush(); last = k; c = 0 } t[++c] = $3 }
      END { flush() }
      function flush() { if (c) print last, "best=" t[1], "median=" t[int((c + 1) / 2)] }'
  done
done
