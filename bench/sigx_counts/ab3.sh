#!/usr/bin/env bash
# Instructions (cachegrind, VELT_THREADS=1) of programs built (LLVM, --release) by three compilers:
# a base and two heads, e.g. a branch and a branch stacked on it. Each compiler builds against the
# std of its own checkout (<velt>/../../../std, a cargo-built velt's tree), with the build cache
# off. Every program is built from this checkout's copy, its output compared with the base's, and
# a binary identical to an earlier side's is not run again.
#
#   bench/sigx_counts/ab3.sh <work dir> <list of programs> <base velt> <head1 velt> <head2 velt>
#
# The list holds repo-relative paths (bench/x.velt), one per line. Prints per program
#   <program> base=<Ir> h1=<Ir> h2=<Ir> h1/base=<%> h2/base=<%> same|DIFF [h1=base] [h2=h1]
# or BUILD-FAIL(<side>) / EXIT(<side>)=<status> (a program that needs an argument or input file) /
# NO-COUNT(<side>) (no instruction count from valgrind: the program failed under it).
# Knobs: JOBS (programs in parallel, default 3). Needs valgrind. Linux.
set -u
command -v valgrind > /dev/null || { echo "ab3.sh: valgrind isn't installed" >&2; exit 1; }
W=$1 LIST=$2
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
# The pinned zig's clang for the fresh homes below.
. "$ROOT/bench/pinned_zig.sh"
export W ROOT V_base=$3 V_h1=$4 V_h2=$5 VELT_BUILD_CACHE=off
mkdir -p "$W/bin" "$W/out" "$W/home"
count() {
  VELT_THREADS=1 timeout 1200 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" 2>&1 >/dev/null |
    sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,
}
one() {
  local p=$1 n s v dir
  n=$(echo "$p" | sed 's#^bench/##; s#\.velt$##; s#/#__#g')
  dir=$ROOT/$(dirname "$p")
  declare -A ir md
  for s in base h1 h2; do
    v=V_$s
    if ! (cd "$dir" && VELT_HOME="$W/home/$s" VELT_STD="$(dirname "${!v}")/../../std" \
      "${!v}" build --release --backend llvm "$(basename "$p")" -o "$W/bin/$n.$s") > "$W/out/$n.$s.build" 2>&1; then
      echo "$p BUILD-FAIL($s)"; return
    fi
    md[$s]=$(md5sum < "$W/bin/$n.$s" | cut -c1-32)
  done
  for s in base h1 h2; do
    if [[ $s != base && ${md[$s]} == "${md[base]}" ]]; then ir[$s]=${ir[base]}; cp "$W/out/$n.base.stdout" "$W/out/$n.$s.stdout"; continue; fi
    if [[ $s == h2 && ${md[h2]} == "${md[h1]}" ]]; then ir[h2]=${ir[h1]}; cp "$W/out/$n.h1.stdout" "$W/out/$n.h2.stdout"; continue; fi
    (cd "$dir" && VELT_THREADS=1 timeout 120 "$W/bin/$n.$s" > "$W/out/$n.$s.stdout" 2> /dev/null)
    local code=$?
    if [[ $code != 0 ]]; then echo "$p EXIT($s)=$code"; return; fi
    ir[$s]=$(cd "$dir" && count "$W/bin/$n.$s")
    if [[ -z ${ir[$s]} ]]; then echo "$p NO-COUNT($s)"; return; fi
  done
  local same=same ident=""
  for s in h1 h2; do cmp -s "$W/out/$n.base.stdout" "$W/out/$n.$s.stdout" || same=DIFF; done
  [[ ${md[h1]} == "${md[base]}" ]] && ident="h1=base "
  [[ ${md[h2]} == "${md[h1]}" ]] && ident="${ident}h2=h1"
  awk -v p="$p" -v b="${ir[base]}" -v x="${ir[h1]}" -v y="${ir[h2]}" -v s="$same" -v i="$ident" 'BEGIN {
    printf "%s base=%d h1=%d h2=%d h1/base=%+.2f%% h2/base=%+.2f%% %s %s\n", p, b, x, y, (x-b)*100/b, (y-b)*100/b, s, i }'
}
export -f one count
xargs -a "$LIST" -P "${JOBS:-3}" -I{} bash -c 'one {}'
