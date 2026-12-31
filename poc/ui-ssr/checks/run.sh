#!/usr/bin/env bash
# Starts the server and runs the browser checks named (default: all). usage: run.sh [name…]
cd "$(dirname "$0")/../app"
PORT=${PORT:-3111} ../out/app > ../out/app.log 2>&1 & pid=$!
sleep 0.5
code=0
for c in ${@:-hydrate late form}; do timeout 50 node ../checks/$c.mjs http://127.0.0.1:${PORT:-3111} || code=1; done
kill $pid; cat ../out/app.log; exit $code
