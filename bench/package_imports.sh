#!/usr/bin/env bash
# What finding the packages of imports costs: instructions (cachegrind) of a no-op `velt build` and of
# `velt check` without caches, on a project with ten dependencies (package_imports.py).
#
#   bench/package_imports.sh <velt> <std> <work dir>
#
# Run it once per compiler, each with its own std and an empty work directory of its own.
set -euo pipefail
velt=$1 std=$2 work=$3
here=$(cd "$(dirname "$0")" && pwd)
python3 "$here/package_imports.py" "$work/project" 10
export VELT_STD=$std VELT_HOME=$work/home
cd "$work/project/app"
refs() {
  valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 |
    sed -n 's/.*I *refs: *//p'
}
"$velt" build
"$velt" build
echo "no-op build: $(refs "$velt" build)"
export VELT_BUILD_CACHE=off
"$velt" check
echo "check:       $(refs "$velt" check)"
