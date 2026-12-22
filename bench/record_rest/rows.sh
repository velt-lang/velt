#!/bin/bash
# Small-maps rows: one release velt, two std trees (base = origin/main's, head = the branch's);
# each program built `--release` with each std (prebuilt hooks off on both sides), then its run
# counted by cachegrind (instructions), arguments `a b` (k-nucleotide: a fasta on stdin).
# Prints `<program> base=<n> head=<n> <change %>` to rows.log. 4 programs at a time.
set -u
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
S=${WORK:-~/velt-build/record-rest}; W=${TREE:-$PWD}; R=$S/rowsrr; mkdir -p $R
L=$R/rows.log; : > $L
BASE=$S/stdbase/std; HEAD=$W/std; VB=$S/abrr/base/velt; VH=$S/rel/release/velt
export PATH=${SIGX_STACK:-~/velt-build/sigx}/node22/bin:$PATH
[ -s $R/fasta.txt ] || node $W/bench/benchmarks-game/fasta/main.js 250000 > $R/fasta.txt
cd $W
progs="bench/record_rest/main.velt bench/hashmap.velt bench/set_algebra.velt bench/counted_records.velt bench/counted_field_any.velt bench/weakmap.velt
bench/json/parse_object.velt bench/json/parse_stringify.velt bench/json/stringify.velt bench/json/parse_value.velt bench/json/any_write.velt
bench/json/build_write.velt bench/json/navigate.velt bench/json/edit.velt bench/json/replacer.velt bench/json/revive.velt
bench/key_order/record_reads.velt bench/key_order/set_index_keys.velt bench/map_keys/map_keys.velt
bench/map_null/bulk_half_null.velt bench/map_null/bulk_nullable.velt bench/map_null/bulk_plain.velt
bench/map_null/live_half_null.velt bench/map_null/live_nullable.velt bench/map_null/live_plain.velt
bench/jsx/main.velt bench/any_text/maps.ts bench/any_text/objects.ts bench/any_ops/has.ts bench/any_ops/literal_flat.velt
bench/any_ops/literal_walk.velt bench/benchmarks-game/k-nucleotide/main.velt"
one() {
  p=$1; n=$(echo $p | tr '/.' '__')
  for side in base head; do
    std=$BASE; [ $side = head ] && std=$HEAD
    d=$(dirname $p); f=$d/$(basename $p | sed 's/\.\(velt\|ts\)$//').rows-sm-$side.${p##*.}
    cp $p $f; echo "// $side" >> $f
    (cd $d && VELT_STD=$std VELT_HOME=$R/home-$side VELT_PREBUILT_HOOKS=0 timeout 1800 $([ $side = head ] && echo $VH || echo $VB) build --release $(basename $f) -o $R/$n.$side > $R/$n.$side.build 2>&1)
    rm -f $f
    [ -x $R/$n.$side ] || { echo "$p $side BUILD-FAIL $(grep -m1 error $R/$n.$side.build | cut -c1-150)" >> $L; return; }
    in=/dev/null; [[ $p == *k-nucleotide* ]] && in=$R/fasta.txt
    (cd $d && setsid timeout 2400 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null $R/$n.$side a b < $in > $R/$n.$side.out 2> $R/$n.$side.cg; echo "exit=$?" >> $R/$n.$side.cg)
  done
  b=$(grep -E "I *refs" $R/$n.base.cg | tr -d ', ' | sed 's/.*refs://'); h=$(grep -E "I *refs" $R/$n.head.cg | tr -d ', ' | sed 's/.*refs://')
  same=$(cmp -s $R/$n.base.out $R/$n.head.out && echo same-output || echo OUTPUT-DIFFERS)
  awk -v p=$p -v b=${b:-0} -v h=${h:-0} -v s=$same -v e="$(grep exit= $R/$n.base.cg) $(grep exit= $R/$n.head.cg)" 'BEGIN{printf "%s base=%d head=%d %+.2f%% %s %s\n", p, b, h, (b>0?100*(h-b)/b:0), s, e}' >> $L
}
export -f one; export R VB VH BASE HEAD L
echo "$progs" | tr ' ' '\n' | grep . | xargs -P 4 -I{} bash -c 'one {}'
echo ROWS-END >> $L
