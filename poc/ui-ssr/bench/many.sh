#!/usr/bin/env bash
# 200 components: size of the program and time of check and release build, compiler before and after.
# usage: many.sh <velt before> <ui before> <velt after> <ui after>
cd "$(dirname "$0")/.."; . ./env.sh
for kind in written both; do
  for k in 1 3; do
    v=${!k}; u=$((k + 1)); UI=$(realpath "${!u}") python3 bench/many.py 200 $kind out/many-$kind
    for r in 1 2 3; do
      echo "// $RANDOM" >> out/many-$kind/src/main.tsx
      s=$(date +%s%N); "$v" check out/many-$kind/src/main.tsx > /dev/null 2>&1; c=$(date +%s%N)
      "$v" build --release out/many-$kind/src/main.tsx -o out/many-prog || exit 1; b=$(date +%s%N)
      echo "$kind $v check $(((c - s) / 1000000)) ms, release $(((b - c) / 1000000)) ms, $(wc -c < out/many-prog) bytes, page $(./out/many-prog | md5sum | cut -c1-8)"
    done
  done
done
