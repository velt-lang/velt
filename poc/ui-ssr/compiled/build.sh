#!/usr/bin/env bash
# The page in each form, bundled and minified, into ../out/compiled; sizes printed.
set -euo pipefail
cd "$(dirname "$0")"
node build.mjs
for f in ../out/compiled/*.js; do echo "$(basename $f) $(wc -c < $f) bytes, $(gzip -9c $f | wc -c) gzip"; done
