#!/usr/bin/env bash
# The three ways must render the same page: sigx's hydration comments are taken out first.
set -euo pipefail
cd "$(dirname "$0")/../out"
for s in small-page large-table-1k deep-tree; do
  node node/shapes.mjs $s html | sed -E 's/<!--[^>]*-->//g' > node.html
  for how in ui hand cx; do ./bench $how $s html > $how.html; cmp node.html $how.html && echo "$s $how same as sigx ($(wc -c < $how.html) bytes)"; done
done
