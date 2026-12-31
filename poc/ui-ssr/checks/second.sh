#!/usr/bin/env bash
# Builds the second app's script, starts its server (out/second) and runs its checks.
cd "$(dirname "$0")/../b/second"
node ../build.mjs browser/main.tsx dist/browser.js || exit 1
PORT=${PORT:-3112} ../../out/second > ../../out/second.log 2>&1 & pid=$!
sleep 0.5
timeout 100 node ../../checks/second.mjs http://127.0.0.1:${PORT:-3112}; code=$?
kill $pid; exit $code
