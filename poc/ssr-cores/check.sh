#!/usr/bin/env bash
# Every renderer's page is the bytes of Node's: check.sh <out>.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
for p in small table tree; do
  node "$here/node/pages.mjs" print "$p" >"$1/node.html"
  for w in std place props; do "$1/scale" "$p" own "$w" print | cmp - "$1/node.html"; done
  "$1/ssr-cores" print "$p" | cmp - "$1/node.html"
  echo "$p: the same bytes, $(wc -c <"$1/node.html")"
done
