#!/usr/bin/env bash
# Run in a fresh directory with base/ and head/ (velt, libvelt_support.a, std).
# REPO points at the source tree, ICOUNT includes the children of the compiler.
set -euo pipefail
: "${VELT_ZIG:?pinned zig}" "${ICOUNT:?instruction counter}" "${REPO:?}"
root=$PWD
mkdir -p examples/apps packages
cp -a "$REPO/packages/http-server" packages/
cp -a "$REPO/examples/apps/todo-api" examples/apps/
cp "$REPO"/examples/{http_hello.velt,package.velt,velt.lock.json} examples/
for case in http_hello todo-api; do
 case "$case" in
  http_hello) src=examples/http_hello.velt;;
  todo-api) src=examples/apps/todo-api/src/main.velt;;
 esac
 for back in cranelift llvm; do
  for s in base head; do
   if test -n "${QUIET_FILE:-}"; then test ! -f "$QUIET_FILE"; fi
   tag=$case-$back
   out=$root/$s/$tag
   h=$out-home
   mkdir -p "$h/tmp"
   timeout -k 10 1100 env -i HOME="$h" VELT_HOME="$h/velt" PATH=/usr/bin:/bin LANG=C.UTF-8 VELT_ZIG="$VELT_ZIG" TMPDIR="$h/tmp" VELT_CACHE_WARM=off VELT_BUILD_CACHE=off VELT_STD="$root/$s/std" "$ICOUNT" "$root/$s/velt" build --release --backend "$back" -v "$src" -o "$out" > "$out.log" 2>&1 || { tail -14 "$out.log"; exit 1; }
   if grep -Ei 'pinned zig|debug build of the runtime|ICE:|debug-alloc' "$out.log"; then exit 1; fi
   if test "$back" = llvm; then grep -q 'compiled by zig' "$out.log"; fi
   echo "$case $back $s build" "$(grep '^icount ' "$out.log")" "$(size -A "$out" | grep '^\.text ')" "$(stat -c %s "$out")"
   nm "$out"*.o | grep -c _Gcast_exit || :
   grep -E "std lines|sema round" "$out.log" || :
  done
 done
done
