#!/usr/bin/env bash
# Starts the server and runs the browser checks named (default: all). usage: run.sh [name…]
cd "$(dirname "$0")/../app"
DEV=true OUT=../out/trap.js ENTRY=browser/trap.tsx bash build.sh browser > /dev/null
PORT=${PORT:-3111} ../out/app > ../out/app.log 2>&1 & pid=$!
sleep 0.5
code=0
for c in ${@:-hydrate late failed form trap}; do timeout 50 node ../checks/$c.mjs http://127.0.0.1:${PORT:-3111} 2>&1 | head -30; [ "${PIPESTATUS[0]}" = 0 ] || code=1; done
kill $pid; cat ../out/app.log; exit $code
