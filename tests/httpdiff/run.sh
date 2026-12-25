#!/usr/bin/env bash
# Compares a Velt HTTP server with Node's on damaged requests (README.md).
#   tests/httpdiff/run.sh [<rounds> [<seed>]]      # 4000 rounds of today's seed
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
rounds="${1:-4000}"
seed="${2:-$(date -u +%Y%m%d)}"
out="$(mktemp -d)"
server=""
trap '[ -z "$server" ] || kill "$server" 2>/dev/null || true; rm -rf "$out"' EXIT
cargo run --quiet --manifest-path "$here/../../Cargo.toml" -p veltc --bin velt -- \
  build "$here/server.velt" -o "$out/server"
"$out/server" >"$out/port" &
server=$!
# The server prints its port once it listens.
until [ -s "$out/port" ]; do
  kill -0 "$server" 2>/dev/null || { echo "the server ended before it listened" >&2; exit 1; }
  sleep 0.1
done
node "$here/compare.mjs" "$(cat "$out/port")" "$rounds" "$seed"
