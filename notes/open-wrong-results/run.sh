#!/usr/bin/env bash
# Builds and runs one program of programs/ and prints its output and exit code.
# Usage: run.sh <velt> <name> [--release]   (VELT_STD, VELT_ZIG and VELT_HOME as for any velt of a checkout)
set -u
velt=$(realpath "$1"); here=$(cd "$(dirname "$0")" && pwd); work=$(mktemp -d)
cp "$here/programs/$2.velt" "$work/main.velt"; cd "$work" || exit 1
timeout 100 "$velt" build ${3:-} main.velt -o prog || { echo "compile exit $?"; exit 1; }
(ulimit -v 8000000; ulimit -c 0; timeout 15 ./prog; echo "exit $?")
