#!/bin/bash
# One program built by velt with extra clang options, one build per option set: CPU time and
# instructions retired (macOS: `/usr/bin/time -l`; elsewhere CPU time only). For #2497 / #4167:
# which LLVM settings (SLP threshold, unrolling) change the code velt's IR gets.
#
# usage: VELT_STD=<std> VELT_SUPPORT_LIB=<release libvelt_support.a> CLANG=<clang> WORK=<dir> \
#   bench/llvm_options_ab.sh <program.velt> "<args>" "" "-mllvm -slp-threshold=-4" "-fno-unroll-loops" ...
# Each option set after the arguments is one build ("" = as velt builds). The options reach
# clang through a wrapper named as VELT_CLANG, so the build, cache key and link are velt's own.
# Prints `<options> instructions=<n> cpu=<s>` lines, best of RUNS (default 3).
set -eu
src=$1
args=$2
shift 2
: "${CLANG:?set CLANG to the clang to wrap}"
: "${WORK:?set WORK to a work directory}"
RUNS=${RUNS:-3}
ROOT=$(cd "$(dirname "$0")/.." && pwd)
VELT=${VELT:-$ROOT/target/release/velt}
mkdir -p "$WORK"

i=0
for opts in "$@"; do
  i=$((i + 1))
  wrap=$WORK/clang-$i
  # The wrapper passes `--version` through unchanged (velt asks it), and adds the options to builds.
  {
    echo '#!/bin/bash'
    echo "for a in \"\$@\"; do [[ \$a == --version || \$a == -v ]] && exec \"$CLANG\" \"\$@\"; done"
    echo "exec \"$CLANG\" \"\$@\" $opts"
  } > "$wrap"
  chmod +x "$wrap"
  VELT_CLANG=$wrap VELT_BUILD_CACHE=off "$VELT" build --release "$src" -o "$WORK/prog-$i" >/dev/null
  best_ins=
  best_cpu=
  for _ in $(seq 1 "$RUNS"); do
    if [[ $(uname) == Darwin ]]; then
      # shellcheck disable=SC2086
      out=$(VELT_THREADS=1 /usr/bin/time -l "$WORK/prog-$i" $args 2>&1 >/dev/null)
      ins=$(awk '/instructions retired/ { print $1 }' <<<"$out")
      cpu=$(awk '/ real / { print $3 + $5 }' <<<"$out")
    else
      # shellcheck disable=SC2086
      out=$( { VELT_THREADS=1 /usr/bin/time -f '%U %S' "$WORK/prog-$i" $args >/dev/null; } 2>&1)
      ins=
      cpu=$(tail -1 <<<"$out" | awk '{ print $1 + $2 }')
    fi
    [[ -z $best_ins || ( -n $ins && $ins -lt $best_ins ) ]] && best_ins=$ins
    [[ -z $best_cpu ]] || awk -v a="$cpu" -v b="$best_cpu" 'BEGIN { exit !(a < b) }' && best_cpu=$cpu
  done
  echo "[${opts:-as velt builds}] instructions=${best_ins:-n/a} cpu=$best_cpu"
done
