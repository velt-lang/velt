#!/usr/bin/env bash
# Linux x86-64. Supply a directory holding old, new, cast1, cast2, cast3 installs,
# each with velt, libvelt_support.a, std and a fresh home. See README.md.
set -euo pipefail
: "${VELT_ZIG:?pinned zig}" "${ICOUNT:?instruction counter}"
here=$(cd "$(dirname "$0")" && pwd)
cd "$1"
root=$PWD
export VELT_CACHE_WARM=off
unset VELT_TRIAL_CAST_TAIL VELT_THREADS
for side in old new cast1 cast2 cast3; do
 cd "$root/$side"
 export VELT_STD="$PWD/std"
 if test "$side" = cast3; then export VELT_TRIAL_CAST_TAIL=1; fi
 for back in cranelift llvm; do
  for p in w_casthot w_castslot w_anyslot any_subclass_calls; do
   if test "$side" = cast3 && test "$p" != w_casthot; then continue; fi
   n=$p-$back
   export VELT_HOME=$PWD/home-$n
   timeout -k 5 180 ./velt build --release --backend "$back" "$root/in/$p.velt" -o "$n" >"$n.log" 2>&1
   if grep -Ei 'pinned zig|debug build of the runtime|ICE:|debug-alloc' "$n.log"; then exit 1; fi
   objdump -d -Mintel --disassemble=_V1BM4size "$n.o" > "$n.size"
   objdump -d -Mintel --disassemble=velt_main "$n.o" > "$n.asm"
   if test "$side" = cast3; then nm "$n.o" | grep '_Gcast_tail'; fi
   echo "$side $n"
   timeout -k 5 30 "$ICOUNT" "./$n" > "$n.out"
   cmp "$n.out" "$root/old/$n.out"
  done
  if test "$side" = old; then continue; fi
  for testname in cast_call_place failB failC; do
   case "$testname" in
    cast_call_place) cp "$here/cast_call_place.velt" .;;
    failB) sed 's/new B(new Sq(i))/new B(new Dot(i))/' "$root/in/w_casthot.velt" > failB.velt;;
    failC) sed 's/new C(new Dot(i))/new C(new Sq(i))/' "$root/in/w_casthot.velt" > failC.velt;;
   esac
   n=$testname-$back
   export VELT_HOME=$PWD/home-$n
   timeout -k 5 120 ./velt build --release --backend "$back" "$testname.velt" -o "$n" >"$n.log" 2>&1
   if test "$side" = cast3 && test "$testname" != cast_call_place; then nm "$n.o" | grep '_Gcast_tail'; fi
   status=0
   timeout -k 5 30 "./$n" > "$n.out" 2> "$n.stderr" || status=$?
   test "$status" = 1
   cmp "$root/new/$testname-cranelift.out" "$n.out"
   cmp "$root/new/$testname-cranelift.stderr" "$n.stderr"
  done
 done
done
