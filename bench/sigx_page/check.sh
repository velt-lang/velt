#!/bin/bash
# Is a program made with sigx (signalxjs/core) still accepted, does it print what Node prints, and how
# often is it checked? For the end of a batch: small programs rarely show what sigx's sources do.
#
# usage: bench/sigx_page/check.sh <velt> <std dir> <work dir> [--instr] [<program> ...]
#   <velt>      the compiler, with its runtime (libvelt_support.a) beside it, a debug build will do
#   <std dir>   the std of the same commit
#   <work dir>  kept between runs: sigx's checkout, and a directory for each compiler
#   --instr     count the instructions of `velt check` too (valgrind, 30 to 60 minutes a program)
#   <program>   page, idle and core by default
#
#   page  components with `useData` by a name, by key getters, with a fetcher that rejects
#   idle  a component whose key getter gives no key: the state shared by all types
#   core  only `velt check`, of runtime-core's own exports (#5671)
#
# Prints a line for each: `<program> ok|REFUSED|FAILED|DIFFERS|ROUNDS rounds=<n> check=<seconds>s [instr=<n>]`,
# then the errors or the difference; exits with 1 unless all are ok. ROUNDS: it was checked more often than
# `most` below allows (3, 3 and 2 when this was written), or its rounds couldn't be counted.
# Takes 2 to 5 minutes; they run at once, with up to 2 GB of memory each.
set -u
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
velt=$(realpath "$1") std=$(realpath "$2") work=$3
shift 3
instr=no programs=()
for a in "$@"; do
  case $a in
    --instr) instr=yes ;;
    *) programs+=("$a") ;;
  esac
done
[ ${#programs[@]} -gt 0 ] || programs=(page idle core)
declare -A most=([page]=6 [idle]=6 [core]=6)
# The commit of sigx whose output the .out files are.
sigx=452906f
mkdir -p "$work"
work=$(cd "$work" && pwd)
kit=$work/sigx-$sigx
if [ ! -d "$kit/check" ]; then
  rm -rf "$kit"
  git clone -q https://github.com/signalxjs/core "$kit" && git -C "$kit" checkout -q "$sigx" || exit 2
  mkdir -p "$kit/node_modules/@sigx" "$kit/check"
  for p in "$kit"/packages/*; do
    ln -s "$p" "$kit/node_modules/@sigx/$(basename "$p")"
  done
  cp "$here/package.velt" "$kit/"
fi
cp "$here"/*.ts "$here"/*.tsx "$kit/check/"
run=$(mktemp -d "$work/run-XXXXXX")
echo "output in $run"

one() { # <program>
  local file=check/$1.tsx verb=run ok=ok
  if [ "$1" = core ]; then file=check/core.ts verb=check; fi
  cd "$kit" || return 2
  VELT_HOME=$run/home-$1 VELT_STD=$std VELT_SEMA_TIMINGS=1 "$velt" "$verb" "$file" > "$run/$1.out" 2> "$run/$1.err"
  local code=$?
  if grep -q ': error: ' "$run/$1.out" "$run/$1.err"; then
    ok=REFUSED
  elif [ $code != 0 ]; then
    ok=FAILED
  elif [ "$verb" = run ] && ! cmp -s "$here/$1.out" "$run/$1.out"; then
    ok=DIFFERS
  fi
  # The last table is the program's; one before it is of the generators.
  local table rounds secs count=
  table=$(tac "$run/$1.err" | sed '/^velt-sema:   check  *[0-9.]* ms  x1$/q')
  # Nothing where no line has a count, which is no "ok".
  rounds=$(awk '/^velt-sema:   round: .* x[0-9]+$/ { sub(/.* x/, ""); n += $0 } END { if (n) print n }' <<< "$table")
  secs=$(sed -nE 's/^velt-sema:   check +([0-9.]+) ms  x1$/\1/p' <<< "$table" | awk '{ printf "%.1f", $1 / 1000 }')
  if [ $ok = ok ] && { [ -z "$rounds" ] || [ "$rounds" -gt "${most[$1]}" ]; }; then ok=ROUNDS; fi
  if [ $instr = yes ]; then
    count=" instr=$(VELT_HOME=$run/home-$1 VELT_STD=$std valgrind --tool=cachegrind --cache-sim=no \
      --cachegrind-out-file="$run/$1.cachegrind" "$velt" check "$file" 2>&1 > /dev/null |
      sed -n 's/.*I[[:space:]]*refs:[[:space:]]*\([0-9,]*\).*/\1/p' | tr -d ,)"
  fi
  {
    echo "$1 $ok rounds=${rounds:-?} check=${secs:-?}s$count"
    case $ok in
      REFUSED) grep -h -A2 ': error: ' "$run/$1.out" "$run/$1.err" | head -30 ;;
      FAILED) grep -v '^velt-sema' "$run/$1.err" | tail -10 ;;
      ROUNDS) echo "more than ${most[$1]} rounds, or no count of them; what started them:"; grep 'started over' "$run/$1.err" | sort | uniq -c ;;
      DIFFERS) diff "$here/$1.out" "$run/$1.out" | head -20 ;;
    esac
  } > "$run/$1.said"
}

for p in "${programs[@]}"; do
  one "$p" &
done
wait
for p in "${programs[@]}"; do
  cat "$run/$p.said"
done
! grep -qE '^[a-z]+ (REFUSED|FAILED|DIFFERS|ROUNDS) ' "$run"/*.said
