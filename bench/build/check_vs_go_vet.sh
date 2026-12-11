#!/usr/bin/env bash
# `velt check` of hello (warm build cache, and the cache off) against `go vet` of the same
# program (warm, and with a fresh GOCACHE so nothing is reused), interleaved by hyperfine; then
# velt's per-stage timings. Needs hyperfine and go.
#   bench/build/check_vs_go_vet.sh [path to velt] [runs]
set -eu
here=$(cd "$(dirname "$0")/../.." && pwd)
velt=${1:-$here/target/release/velt}
runs=${2:-20}
work=$(mktemp -d)
mkdir -p "$work/gohello"
printf 'module hello\n\ngo 1.22\n' > "$work/gohello/go.mod"
printf 'package main\n\nimport "fmt"\n\nfunc main() {\n\tfmt.Println("Hello, world!")\n}\n' > "$work/gohello/main.go"
hello=$here/tests/golden/m1/hello.velt
export VELT_STD=$here/std
cd "$work/gohello"
go vet . && "$velt" check "$hello"
hyperfine -N -w 3 -r "$runs" \
  -n "velt check (warm)" "$velt check $hello" \
  -n "velt check (cache off)" "env VELT_BUILD_CACHE=off VELT_STD=$here/std $velt check $hello" \
  -n "go vet (warm)" "go vet ." \
  -n "go vet (fresh GOCACHE)" "env GOCACHE=$work/gocache go vet -a ."
echo "--- velt check -v (warm)"
"$velt" check -v "$hello" 2>&1 | tail -8
