#!/usr/bin/env bash
# Two compilers compared on what the `with` checks must keep (#4182: the checks summarize only the
# functions they may ask about): the debug VIR and the errors of every program of LIST must be the
# same (a program that fails must fail alike), then the fewest instructions each compiler retires
# building hello and a generated 10,000-function app (RUNS builds each, interleaved; build both
# compilers with --release).
#
#   locked_summaries_ab.sh BASE_VELT HEAD_VELT STD LIST [RUNS]
#
# LIST holds one program per line, relative to the repository. Pass a byte-identical copy of BASE
# as HEAD once to see how much the rows move by themselves. Instructions are velt's own:
# `/usr/bin/time -l` on macOS, `perf stat -e instructions:u` on Linux.
set -uo pipefail
BASE=$1
HEAD=$2
export VELT_STD=$3
LIST=$4
RUNS=${5:-7}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
W=$(mktemp -d)
trap 'rm -rf "$W"' EXIT
cd "$ROOT" || exit 1

same=0; differ=0; fail=0
while read -r p; do
  [ -n "$p" ] || continue
  "$BASE" build "$p" --emit vir > "$W/b.vir" 2> "$W/b.err"; b=$?
  "$HEAD" build "$p" --emit vir > "$W/h.vir" 2> "$W/h.err"; h=$?
  if [ $b != 0 ] || [ $h != 0 ]; then
    if [ $b != $h ] || ! cmp -s "$W/b.err" "$W/h.err"; then
      echo "builds or errors differ: $p ($b vs $h)"; differ=$((differ+1))
    else
      fail=$((fail+1))
    fi
  elif cmp -s "$W/b.vir" "$W/h.vir"; then
    same=$((same+1))
  else
    echo "VIR differs: $p"; differ=$((differ+1))
  fi
done < "$LIST"
echo "debug VIR: same $same, differs $differ, fail alike $fail"

python3 "$ROOT/bench/compile/scale/app.py" 10000 "$W/app10k" > /dev/null
count() {
  if [ "$(uname)" = Darwin ]; then
    /usr/bin/time -l "$@" > "$W/run.out" 2>&1
    awk '/instructions retired/ {print $1}' "$W/run.out"
  else
    perf stat -x, -e instructions:u "$@" 2>&1 > /dev/null | awk -F, '/instructions/ {print $1}'
  fi
}
for prog in tests/golden/m1/hello.velt "$W/app10k/main.velt"; do
  : > "$W/base.n"; : > "$W/head.n"
  for _ in $(seq 1 "$RUNS"); do
    count "$BASE" build "$prog" -o "$W/out" >> "$W/base.n"
    count "$HEAD" build "$prog" -o "$W/out" >> "$W/head.n"
  done
  echo "$(basename "$(dirname "$prog")")/$(basename "$prog"): base $(sort -n "$W/base.n" | head -1)" \
    "head $(sort -n "$W/head.n" | head -1) instructions (fewest of $RUNS)"
done
[ $differ = 0 ]
