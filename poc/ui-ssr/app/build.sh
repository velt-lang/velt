#!/usr/bin/env bash
# The browser's script from the same .tsx, with esbuild; then the server with velt.
# usage: build.sh [browser] ; DEV=true keeps the messages for development.
set -euo pipefail
cd "$(dirname "$0")"
. ../env.sh
../bench/node/node_modules/.bin/esbuild ${ENTRY:-browser/main.tsx} --bundle --minify --format=esm --target=es2022 --define:__DEV__=${DEV:-false} --outfile=${OUT:-dist/browser.js} --log-level=warning
echo "browser.js $(wc -c < ${OUT:-dist/browser.js}) bytes, $(gzip -9c ${OUT:-dist/browser.js} | wc -c) gzip"
[ "${1:-}" = browser ] || velt build --release -o ../out/app
