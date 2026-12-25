#!/bin/bash
# Rows of the for...in record walk: base and head release compilers, each with its own std
# (base = the merge base's tree, head = this branch's), every program built `--release` with
# prebuilt hooks off on both sides and its run counted by cachegrind (instructions).
# Usage: for_in_rows.sh <base velt> <base std> <head velt> <head std> <out dir>
# Prints `<program> base=<n> head=<n> <change %> <same-output|OUTPUT-DIFFERS>` to <out>/rows.log.
set -u
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
VB=$1; BASE=$2; VH=$3; HEAD=$4; R=$5; mkdir -p $R
L=$R/rows.log; : > $L
cd "$(dirname "$0")/../.."
progs="bench/for_in/main.velt bench/for_in/key_list.velt bench/jsx/main.velt bench/counted_records.velt
bench/json/parse_object.velt bench/json/stringify.velt bench/json/navigate.velt bench/json/edit.velt
bench/key_order/record_reads.velt bench/key_order/set_index_keys.velt bench/any_ops/literal_walk.velt
bench/any_text/objects.ts bench/hashmap.velt"
one() {
  p=$1; n=$(echo $p | tr '/.' '__')
  for side in base head; do
    std=$BASE; v=$VB; [ $side = head ] && { std=$HEAD; v=$VH; }
    d=$(dirname $p); f=$d/$(basename $p | sed 's/\.\(velt\|ts\)$//').rows-fi-$side.${p##*.}
    cp $p $f; echo "// $side" >> $f
    (cd $d && VELT_STD=$std VELT_HOME=$R/home-$side VELT_PREBUILT_HOOKS=0 timeout 1800 $v build --release $(basename $f) -o $R/$n.$side > $R/$n.$side.build 2>&1)
    rm -f $f
    [ -x $R/$n.$side ] || { echo "$p $side BUILD-FAIL" >> $L; return; }
    (cd $d && setsid timeout 2400 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null $R/$n.$side a b < /dev/null > $R/$n.$side.out 2> $R/$n.$side.cg; echo "exit=$?" >> $R/$n.$side.cg)
  done
  b=$(grep -E "I *refs" $R/$n.base.cg | tr -d ', ' | sed 's/.*refs://'); h=$(grep -E "I *refs" $R/$n.head.cg | tr -d ', ' | sed 's/.*refs://')
  same=$(cmp -s $R/$n.base.out $R/$n.head.out && echo same-output || echo OUTPUT-DIFFERS)
  awk -v p=$p -v b=${b:-0} -v h=${h:-0} -v s=$same 'BEGIN{printf "%s base=%d head=%d %+.2f%% %s\n", p, b, h, (b>0?100*(h-b)/b:0), s}' >> $L
}
export -f one; export R VB VH BASE HEAD L
echo "$progs" | tr ' ' '\n' | grep . | xargs -P 4 -I{} bash -c 'one {}'
echo ROWS-END >> $L
