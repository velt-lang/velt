#!/usr/bin/env bash
# The rows of #3986 (console.log's line breaking keeps its layout between values): cachegrind
# instructions of the `velt` process (release toolchains, one thread, an empty VELT_HOME, the
# build cache and stamp off) for `check`, `build` and `build --release` of hello, the 10k-line
# application of bench/compile/scale/app.py and the two inspect programs whose build changed,
# then the runs of bench/inspect's programs and bench/json's (programs_ab.sh). Linux only.
#
#   bench/inspect/layout_reuse_rows.sh WORK NAME=TREE=VELT NAME=TREE=VELT
#
# Prints `<program> <command> base=<n> head=<n> <change>` per build row, then programs_ab.sh's.
set -euo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
[ $# -eq 3 ] || { echo "usage: bench/inspect/layout_reuse_rows.sh WORK A=TREE=VELT B=TREE=VELT" >&2; exit 2; }
WORK=$1
mkdir -p "$WORK"
WORK=$(cd "$WORK" && pwd)
HERE=$(cd "$(dirname "$0")" && pwd)
IFS== read -r _ BT BV <<< "$2"
IFS== read -r _ HT HV <<< "$3"
printf 'console.log("hello");\n' > "$WORK/hello.velt"
[ -f "$WORK/app10k/main.velt" ] || python3 "$HERE/../compile/scale/app.py" 10000 "$WORK/app10k" > /dev/null
count() { # <tree> <velt> <dir> <command...>: the velt process's instructions
  local tree=$1 velt=$2 dir=$3 home
  shift 3
  home=$(mktemp -d "$WORK/home.XXXXXX")
  (cd "$dir" && VELT_HOME=$home VELT_THREADS=1 VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off \
    VELT_STD="$tree/std" valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null \
    "$velt" "$@" 2>&1 > /dev/null | sed -n 's/.*I *refs: *//p' | tr -d ,)
}
for spec in "hello:$WORK:hello.velt" "app10k:$WORK/app10k:main.velt" \
  "log_object:$HERE:log_object.velt" "run_format_s:$HERE:run_format_s.velt"; do
  IFS=: read -r name dir file <<< "$spec"
  for cmd in check build "build --release"; do
    out=()
    [ "$cmd" = check ] || out=(-o "$WORK/out.bin")
    # shellcheck disable=SC2086
    b=$(count "$BT" "$BV" "$dir" $cmd "$file" "${out[@]}")
    # shellcheck disable=SC2086
    h=$(count "$HT" "$HV" "$dir" $cmd "$file" "${out[@]}")
    awk -v n="$name $cmd" -v b="$b" -v h="$h" \
      'BEGIN { printf "%s base=%d head=%d %+.2f%%\n", n, b, h, (h - b) * 100 / b }'
  done
done
bash "$HERE/programs_ab.sh" "$WORK/runs" "$2" "$3" -- "$HERE"/run_*.velt "$HERE"/log_*.velt \
  "$HERE"/../json/*.velt
