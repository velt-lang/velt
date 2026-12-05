#!/usr/bin/env bash
# usage: bench/sigx/fallback_rows.sh <base velt> <head velt> <std> <sigx checkout> <entry>
# Instructions retired by `velt check` (macOS `/usr/bin/time -l`; Linux: run under cachegrind
# instead) of hello, of a 10,000-function app (bench/compile/scale/app.py) and of one sigx kit
# entry (path relative to the checkout), base and head interleaved, 3 runs each; the build
# cache off and one thread. Rows of #3041 (a check with only proxy trap variables falling back).
set -uo pipefail
BASE=$1 HEAD=$2 STD=$3 SIGX=$4 ENTRY=$5
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
WORK=$(mktemp -d)
python3 "$ROOT/bench/compile/scale/app.py" 10000 "$WORK/app10k" > /dev/null
export VELT_STD=$STD VELT_BUILD_CACHE=off VELT_THREADS=1
instr() {
  local dir=$1
  shift
  (cd "$dir" && /usr/bin/time -l "$@" > /dev/null 2> "$WORK/time.err"
    grep "instructions retired" "$WORK/time.err" | awk '{print $1}')
}
rows=("hello|$ROOT|tests/golden/m1/hello.velt" "app10k|$WORK/app10k|main.velt" "sigx|$SIGX|$ENTRY")
for row in "${rows[@]}"; do
  IFS='|' read -r name dir file <<< "$row"
  for _ in 1 2 3; do
    echo "$name base $(instr "$dir" "$BASE" check "$file")"
    echo "$name head $(instr "$dir" "$HEAD" check "$file")"
  done
done
