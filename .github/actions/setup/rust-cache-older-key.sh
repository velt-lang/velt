#!/usr/bin/env bash
# Prints the rust-cache key of `main` when it isn't <own key>, else nothing: the entry a job whose
# change moved the key (a new crate, an updated dependency) can still start from. Cargo compiles
# only the dependencies that differ from it, where a job without any entry compiles them all.
#   rust-cache-older-key.sh <own key>
# Run from the root of a git checkout. It reads main's files into a clone of its own: fetching main
# into the checkout with `--depth` could cut the history other steps read.
# crates/xtask/src/cache_key_tests.rs tests it.
set -euo pipefail
own=$1
script=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/rust-cache-key.sh
url=$(git remote get-url origin)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cd "$dir"
git init -q .
git config core.autocrlf false
git remote add origin "$url"
git fetch -q --depth=1 --filter=blob:none origin refs/heads/main
# What rust-cache-key.sh reads.
git ls-tree -r --name-only FETCH_HEAD |
  grep -E '^(rust-toolchain\.toml|Cargo\.(toml|lock)|crates/.+/Cargo\.toml|\.cargo/config(\.toml)?)$' |
  git checkout -q FETCH_HEAD --pathspec-from-file=-
main=$(bash "$script")
[ "$main" = "$own" ] || echo "$main"
