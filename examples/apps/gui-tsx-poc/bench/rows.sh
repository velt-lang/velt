#!/usr/bin/env bash
# Cost rows of the proof of concept (POC.md, "Cost"): release builds of the benches, their
# instructions under cachegrind (base, build, update: the differences are the costs), and the
# frame times in a window under Xvfb. Linux, valgrind, Xvfb.
#
#   bench/rows.sh VELT OUT_DIR
set -eu
V=${1:?velt binary}
OUT=${2:?output directory}
HERE=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$OUT"
cd "$HERE"
for b in base build update layout frames; do
  VELT_BUILD_CACHE=off "$V" build --release "bench/$b.velt" -o "$OUT/$b" > "$OUT/$b.build.log" 2>&1
done
cg() {
  VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,
}
for r in 1 2; do
  echo "run $r: base $(cg "$OUT/base") build $(cg "$OUT/build") update $(cg "$OUT/update") layout $(cg "$OUT/layout")"
done
for r in 1 2 3; do
  xvfb-run -a -s "-screen 0 1024x768x24 -noreset" "$OUT/frames"
done
