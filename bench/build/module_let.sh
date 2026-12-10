#!/usr/bin/env bash
# Release edit builds of examples/apps/todo-api: a body edit of main, and a new module-level
# `let` in main.velt (read by main). Prints the codegen line of `--timings` (cached units of
# all) and the wall time of each build. The build cache is warmed by the first builds and every
# build compiles (VELT_BUILD_STAMP=off).
#
#   bench/build/module_let.sh <velt binary> [work dir]
set -euo pipefail
velt=$(realpath "$1")
here=$(cd "$(dirname "$0")/../.." && pwd)
work=${2:-$(mktemp -d)}
# The app's packages are path dependencies (../../../packages): copy both, laid out the same.
app="$work/examples/apps/todo-api"
if [ ! -d "$app" ]; then
  mkdir -p "$work/examples/apps"
  cp -r "$here/examples/apps/todo-api" "$app"
  cp -r "$here/packages" "$work/packages"
fi
main="$app/src/main.velt"
cp "$main" "$work/main.orig"
export VELT_BUILD_STAMP=off
# A build cache of its own: the machine's would serve units an earlier run of this script compiled
# for the same edits.
export VELT_BUILD_CACHE="$work/build-cache"

build() {
  local label=$1
  local t0 t1
  t0=$(date +%s%N)
  (cd "$app" && "$velt" build --release --timings src/main.velt -o "$work/app") > "$work/$label.log" 2>&1
  t1=$(date +%s%N)
  printf '%-14s %6d ms  %s\n' "$label" $(((t1 - t0) / 1000000)) \
    "$(grep -iE 'codegen units|cached' "$work/$label.log" | head -1 | tr -s ' ')"
}

# Warm: the original, three times (the later ones all cache hits).
build warm1
build warm2
build warm3
# A body edit of main: a string literal changed, no new call.
cp "$work/main.orig" "$main"
sed -i 's|todo api on|todo api at|' "$main"
build body-edit
# A new module-level `let` (an i64 as the port is), read where main prints the port.
cp "$work/main.orig" "$main"
printf '\nlet addedCounter: i64 = 1;\n' >> "$main"
sed -i 's|${server.port}`|${server.port} ${addedCounter}`|' "$main"
build new-let
# Again: the same edit, all from the cache.
build new-let-again
cp "$work/main.orig" "$main"
