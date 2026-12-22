#!/usr/bin/env bash
# Rows of the markdown example against pulldown-cmark called from Rust, by instructions
# (cachegrind, Linux): a long document (docs/internals/design/c-ffi.md) and a one-line one, each
# rendered n times by bench/rust and by bench/bench.velt (`toHtml`, `toHtmlAsync`), release
# builds. Prints instructions per render.
#
# VELT=<velt binary> bash examples/apps/markdown/bench/rows.sh <work dir>
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
app=$(dirname "$here")
repo=$(cd "$app/../../.." && pwd)
work=${1:?a work directory}
velt=${VELT:?the velt binary}
mkdir -p "$work"

cp "$repo/docs/internals/design/c-ffi.md" "$work/long.md"
printf 'A *short* paragraph with `code` and a [link](https://veltlang.com).\n' > "$work/short.md"

CARGO_TARGET_DIR="$work/rust-target" cargo build --release --locked --quiet \
  --manifest-path "$here/rust/Cargo.toml"
rust="$work/rust-target/release/cmark-bench"
(cd "$app" && "$velt" build --release bench/bench.velt -o "$work/velt-bench")

# Instructions of one run, from cachegrind's summary line.
instructions() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 \
    | sed -n 's/.*I *refs: *//p' | tr -d ','
}

# Instructions per render: (a run of n) - (a run of none), over n.
row() {
  local name=$1 n=$2
  shift 2
  local full none
  full=$(instructions "$@" "$n")
  none=$(instructions "$@" 0)
  echo "$name: $(( (full - none) / n )) per render (n = $n)"
}

for doc in long short; do
  if [ "$doc" = long ]; then n=20; na=20; else n=20000; na=2000; fi
  echo "== $doc.md ($(wc -c < "$work/$doc.md") bytes)"
  row "rust" "$n" "$rust" "$work/$doc.md"
  row "velt toHtml" "$n" "$work/velt-bench" sync "$work/$doc.md"
  row "velt toHtmlAsync" "$na" "$work/velt-bench" async "$work/$doc.md"
done
