#!/usr/bin/env bash
# Where the instructions of a shape go, by function. usage: profile.sh <shape> <n> [how] [lines]
set -euo pipefail
cd "$(dirname "$0")/velt"; . ../../env.sh
[ -n "${KEEP:-}" ] || VELT_LINKER=$root/bench/sigx_counts/keepsyms.sh velt build --release -o ../../out/bench-syms
cd ../../out
VELT_THREADS=1 valgrind --tool=callgrind --callgrind-out-file=cg.out ./bench-syms "${3:-ui}" "$1" count "$2" > /dev/null 2>&1
callgrind_annotate cg.out 2>/dev/null | grep -E '^ *[0-9,]+ \(' | head -"${4:-30}" | sed -E 's/\[.*//' | cut -c1-150
