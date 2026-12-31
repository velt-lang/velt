#!/usr/bin/env bash
# The browser's script from the same .tsx, with esbuild; then the server with velt.
set -euo pipefail
cd "$(dirname "$0")"
. ../env.sh
../bench/node/node_modules/.bin/esbuild browser/main.tsx --bundle --minify --format=esm --target=es2022 --outfile=dist/browser.js --log-level=warning
echo "browser.js $(wc -c < dist/browser.js) bytes, $(gzip -9c dist/browser.js | wc -c) gzip"
[ "${1:-}" = browser ] || velt build --release -o ../out/app
