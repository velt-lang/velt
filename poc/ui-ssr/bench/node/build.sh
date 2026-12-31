#!/usr/bin/env bash
# Builds the Node programs with sigx's production build.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p ../../out/node
for f in "$@"; do
  node_modules/.bin/esbuild "$f.tsx" --bundle --platform=node --format=esm --jsx=automatic --jsx-import-source=sigx \
    --define:process.env.NODE_ENV='"production"' --define:__DEV__=false --conditions=production --external:node:* --outfile="../../out/node/$f.mjs" --log-level=warning
done
