#!/bin/bash
# Rows for #379 records part 1a: two release compilers, each with its own std and release runtime
# beside it (`VB`, `VH`: directories holding `velt`, `libvelt_support.a` and `std/`). Each program
# is built `--release` by each (prebuilt hooks off on both sides), then its run is counted by
# cachegrind (instructions); `velt check` of examples/todo_api.velt and a hello world is counted
# the same way (one thread), and `velt build` of a few programs. Prints `<what> base=<n> head=<n> <change %>` to $WORK/rows.log.
#
# usage: VB=<base dir> VH=<head dir> WORK=<dir> bench/records/rows_ab.sh   (from the tree's root)
set -u
. "$(dirname "${BASH_SOURCE[0]}")/../pinned_zig.sh"
: "${VB:?}" "${VH:?}" "${WORK:?}"
R=$WORK; mkdir -p $R; L=$R/rows.log; : > $L
progs="bench/records/literal_ops.velt bench/record_rest/main.velt bench/hashmap.velt bench/counted_records.velt
bench/records/str_literals.velt
bench/counted_field_any.velt bench/json/parse_object.velt bench/json/parse_stringify.velt bench/json/stringify.velt
bench/json/parse_value.velt bench/json/any_write.velt bench/json/build_write.velt bench/json/navigate.velt
bench/json/edit.velt bench/key_order/record_reads.velt bench/map_keys/map_keys.velt bench/jsx/main.velt
bench/any_text/maps.ts bench/any_text/objects.ts bench/any_ops/has.ts bench/any_ops/literal_flat.velt
bench/any_ops/literal_walk.velt bench/records/shape_miss8.velt bench/records/shape_late8.velt
bench/records/shape_mix8.velt bench/records/shape_miss6.velt bench/records/shape_late6.velt
bench/records/shape_late4.velt bench/records/shape_miss4.velt bench/records/grow2.velt
bench/records/grow4.velt bench/records/grow8.velt bench/records/grow_call2.velt bench/records/shape_for_in.velt
bench/records/shape_for_in_call.velt bench/records/shape_for_in_empty.velt bench/records/spread_rest.velt
bench/records/overwrite.velt
bench/records/shape_in_rotate.velt bench/records/shape_by_name.velt"
cg() { # <out prefix> <cmd...>: instructions of the command, output kept
  local o=$1; shift
  setsid timeout 2400 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null "$@" > $o.out 2> $o.cg
  echo "exit=$?" >> $o.cg
  grep -E "I *refs" $o.cg | tr -d ', ' | sed 's/.*refs://'
}
row() { # <what> <base n> <head n> <same?>
  awk -v p="$1" -v b=${2:-0} -v h=${3:-0} -v s="$4" 'BEGIN{printf "%s base=%d head=%d %+.2f%% %s\n", p, b, h, (b>0?100*(h-b)/b:0), s}' >> $L
}
one() {
  p=$1; n=$(echo $p | tr '/.' '__'); declare -A ins
  for side in base head; do
    v=$VB; [ $side = head ] && v=$VH
    d=$(dirname $p); f=$d/$(basename $p | sed 's/\.\(velt\|ts\)$//').rows-1a-$side.${p##*.}
    cp $p $f; echo "// $side" >> $f
    (cd $d && VELT_STD=$v/std VELT_HOME=$R/home-$side VELT_PREBUILT_HOOKS=0 timeout 1800 $v/velt build --release $(basename $f) -o $R/$n.$side > $R/$n.$side.build 2>&1)
    rm -f $f
    [ -x $R/$n.$side ] || { echo "$p $side BUILD-FAIL $(grep -m1 error $R/$n.$side.build | cut -c1-150)" >> $L; return; }
    ins[$side]=$(cd $d && cg $R/$n.$side $R/$n.$side a b)
  done
  row $p "${ins[base]}" "${ins[head]}" "$(cmp -s $R/$n.base.out $R/$n.head.out && echo same-output || echo OUTPUT-DIFFERS)"
}
check_row() { # <what> <file>
  declare -A ins
  for side in base head; do
    v=$VB; [ $side = head ] && v=$VH
    ins[$side]=$(VELT_THREADS=1 VELT_PREBUILT_HOOKS=0 VELT_STD=$v/std VELT_HOME=$R/home-$side cg $R/check-$1.$side $v/velt check $2)
  done
  row "check $1" "${ins[base]}" "${ins[head]}" ""
}
export -f one cg row; export R VB VH L
echo "$progs" | tr ' ' '\n' | grep . | xargs -P 4 -I{} bash -c 'one {}'
printf 'function main() {\n  console.log("hello");\n}\n' > $R/hello.velt
for s in base head; do v=$VB; [ $s = head ] && v=$VH; VELT_THREADS=1 VELT_PREBUILT_HOOKS=0 VELT_STD=$v/std VELT_HOME=$R/home-$s $v/velt check examples/todo_api.velt > /dev/null 2>&1; done
check_row hello $R/hello.velt
check_row todo_api examples/todo_api.velt
build_row() { # <what> <file>: `velt build` (debug) of the file, the compile itself counted
  declare -A ins
  for side in base head; do
    v=$VB; [ $side = head ] && v=$VH
    ins[$side]=$(VELT_THREADS=1 VELT_PREBUILT_HOOKS=0 VELT_BUILD_CACHE=off VELT_STD=$v/std VELT_HOME=$R/home-$side cg $R/build-$1.$side $v/velt build $2 -o $R/build-$1.$side.exe)
  done
  row "build $1" "${ins[base]}" "${ins[head]}" ""
}
build_row any_record_cast tests/golden/lang/any_record_cast.velt
build_row json_records bench/json/parse_object.velt
echo ROWS-END >> $L
