#!/usr/bin/env bash
# Existing JSX providers give the same code: the VIR of every JSX golden and of the JSX benchmark
# with the compiler before and after. usage: same_code.sh <velt before> <velt after>
cd "$(dirname "$0")/../../.."; . poc/ui-ssr/env.sh
t=$(mktemp -d); same=0; differ=0
for f in tests/golden/lang/jsx*.{velt,tsx} tests/golden/lang/errors/jsx*.{velt,tsx} tests/golden/std/*jsx*.velt bench/jsx/main.velt; do
  [ -f "$f" ] || continue
  for s in 1 2; do VELT_HOME=$t/home${s} "${!s}" build --release --emit=vir "$f" > $t/$s 2>&1; done
  if cmp -s $t/1 $t/2; then same=$((same + 1)); else differ=$((differ + 1)); echo "differs: $f"; fi
done
echo "$same the same, $differ differ"
