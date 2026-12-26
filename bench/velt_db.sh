#!/usr/bin/env bash
# Prints the directory of a checkout of github.com/velt-lang/db (the database packages and their
# benchmarks, bench/db and bench/sqlite there) at the commit bench/feed/velt/package.velt pins, for
# the scripts here that run those benchmarks. Fetched once into $CARGO_TARGET_DIR/velt-db (or
# <repo>/target/velt-db). $VELT_DB names a checkout to use instead, as it is.
set -euo pipefail
if [ -n "${VELT_DB:-}" ]; then
  echo "$VELT_DB"
  exit
fi
root=$(cd "$(dirname "$0")/.." && pwd)
rev=$(sed -n 's/.*rev: "\([0-9a-f]\{40\}\)".*/\1/p' "$root/bench/feed/velt/package.velt")
if [ -z "$rev" ]; then
  echo "$0: bench/feed/velt/package.velt pins no commit of velt-lang/db" >&2
  exit 1
fi
dir=${CARGO_TARGET_DIR:-$root/target}/velt-db
if [ "$(git -C "$dir" rev-parse -q --verify HEAD 2>/dev/null)" != "$rev" ] || ! [ -e "$dir/.git" ]; then
  git init -q "$dir"
  git -C "$dir" fetch -q --depth 1 https://github.com/velt-lang/db "$rev"
  git -C "$dir" checkout -q --detach "$rev"
fi
echo "$dir"
