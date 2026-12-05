#!/usr/bin/env bash
# Time of `velt check` of one block with a chain of N forward closures, `c_i` calling
# `c_{i+1}`, the last one reading a `const` declared after them, with a statement between
# (`body/forward_consts.rs`'s `may_run_between` follows the chain for each forward `const`).
# Wall time, one run per N: compare base and head on one machine, interleaved. <velt binary>
# is an absolute path (the program is checked from its own directory).
#
#   bench/forward_const_chain.sh <velt binary> [N ...]     (default N: 100 200 400 800)
set -eu
velt=$1
shift
sizes=${*:-100 200 400 800}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for n in $sizes; do
  f="$work/chain$n.velt"
  {
    echo "function main(): void {"
    for ((i = 0; i < n - 1; i++)); do
      echo "  const c$i = (): number => c$((i + 1))() + 1;"
    done
    echo "  const c$((n - 1)) = (): number => k;"
    echo "  console.log(\"start\");"
    echo "  const k = 1;"
    echo "  console.log(c0());"
    echo "}"
    echo "main();"
  } > "$f"
  start=$(date +%s%N)
  (cd "$work" && "$velt" check "chain$n.velt" > /dev/null)
  end=$(date +%s%N)
  echo "chain $n: $(((end - start) / 1000000)) ms"
done
