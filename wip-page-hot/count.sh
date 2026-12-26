#!/bin/bash
# count.sh <work dir a> <work dir b>: instructions per round of each scenario, start-up left out ((n2 - n1) / rounds), a against b
set -u
ulimit -S -s 262144
export VELT_THREADS=1
rows="page 50 250;table 2 6;small 50 250;deep 5 15;signals 10 110"
one() {
  valgrind --tool=cachegrind --cache-sim=no --main-stacksize=268435456 --cachegrind-out-file="$1/cg-$2-$3" "$1/hot" "$2" "$3" \
    > "$1/out-$2-$3" 2> "$1/err-$2-$3"; echo "exit $?" >> "$1/out-$2-$3"
}
export -f one
IFS=';'; for r in $rows; do IFS=' '; set -- $r "$@"; for d in "$4" "$5"; do echo "$d $1 $2"; echo "$d $1 $3"; done; shift 3; done |
  xargs -P4 -L1 bash -c 'one "$@"' _
ir() { sed -n 's/.*I *refs: *\([0-9,]*\).*/\1/p' "$1" | tr -d ,; }
IFS=';'; for r in $rows; do IFS=' '; set -- $r "$@"
  a=$(( ($(ir "$4/err-$1-$3") - $(ir "$4/err-$1-$2")) / ($3 - $2) )); b=$(( ($(ir "$5/err-$1-$3") - $(ir "$5/err-$1-$2")) / ($3 - $2) ))
  same=OUTPUT-DIFFERS; cmp -s "$4/out-$1-$3" "$5/out-$1-$3" && grep -q '^exit 0$' "$5/out-$1-$3" && same=same-output
  awk -v n="$1" -v a=$a -v b=$b -v s=$same 'BEGIN { printf "%-8s %12d -> %12d  %+.2f %%  %s\n", n, a, b, (b / a - 1) * 100, s }'; shift 3; done
