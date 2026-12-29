#!/usr/bin/env bash
# Linux x86-64. From a fresh directory with base/ and head/ (velt, libvelt_support.a, std).
# VELT_REPO and SIGX_KIT name a checkout and the check.sh sigx kit.
# ICOUNT counts the command's user instructions including those of children.
set -euo pipefail
: "${VELT_ZIG:?pinned zig}" "${ICOUNT:?instruction counter}" "${VELT_REPO:?}" "${SIGX_KIT:?}"
root=$PWD
mkdir -p inputs
echo 'console.log("hello");' >inputs/hello.velt
cp "$VELT_REPO"/bench/strings_utf16/json.velt inputs/json.velt
mkdir -p bench/http/serve_cost packages
cp -a "$VELT_REPO"/packages/http-server packages/
cp "$VELT_REPO"/bench/http/serve_cost/{package.velt,velt.lock.json} bench/http/serve_cost/
sed -n '/^import { serve } from "http-server";/,/^}/{p; /^}/q;}' "$VELT_REPO/packages/http-server/README.md" >bench/http/serve_cost/example.velt
grep -q 'server.close();' bench/http/serve_cost/example.velt
for case in ${CASES:-hello json server page}; do
 case "$case" in
  hello|json) dir=$root/inputs; src=$case.velt;;
  server) dir=$root/bench/http/serve_cost; src=example.velt;;
  page) dir=$SIGX_KIT; src=check/page.tsx;;
 esac
 for back in cranelift llvm; do
  for s in base head; do
   tag=$case-$back
   out=$root/$s/$tag
   h=$out-home
   mkdir -p "$h/tmp"
   cd "$dir"
   slot=()
   if test "$case" = page; then
    df -h /home
    test "$(df --output=avail -BG /home | tail -1 | tr -dc 0-9)" -gt 12
    if test -n "${SLOT:-}"; then slot=(bash "$SLOT"); fi
   fi
   timeout -k 10 2700 "${slot[@]}" env -i HOME="$h" VELT_HOME="$h/velt" PATH=/usr/bin:/bin LANG=C.UTF-8 VELT_ZIG="$VELT_ZIG" TMPDIR="$h/tmp" VELT_CACHE_WARM=off VELT_BUILD_CACHE=off VELT_STD="$root/$s/std" "$ICOUNT" "$root/$s/velt" build --release --backend "$back" -v "$src" -o "$out" > "$out.log" 2>&1 || { tail -20 "$out.log"; exit 1; }
   if grep -Ei 'pinned zig|debug build of the runtime|ICE:|debug-alloc' "$out.log"; then exit 1; fi
   if test "$back" = llvm; then grep -q 'compiled by zig' "$out.log"; fi
   echo "$case $back $s build" "$(grep '^icount ' "$out.log")" "$(size -A "$out" | grep '^\.text ')" "$(stat -c %s "$out")"
   nm "$out"*.o | grep -c _Greportmain || :
   grep -E "std lines|sema round" "$out.log" || :
   if test "$case" = hello && test "$s" = head; then
    diff <(grep 'std lines loaded' "$root/base/$tag.log") <(grep 'std lines loaded' "$out.log")
    a=$(awk '/^icount /{print $2}' "$root/base/$tag.log")
    b=$(awk '/^icount /{print $2}' "$out.log")
    test "$((1000*b))" -le "$((1003*a))"
   fi
   if test "$case" != page; then
    count=1
    if test "$case" = server; then count=5; fi
    for ((i=0;i<count;i++)); do
     env VELT_THREADS=2 timeout -k 5 90 "$ICOUNT" "$out" > "$out-$i.out" 2> "$out-$i.err" || { tail -10 "$out-$i.err"; exit 1; }
     cmp "$out-$i.out" "$root/base/$tag-0.out"
     grep -q '^icount ' "$out-$i.err"
     echo "$case $back $s run" "$(cat "$out-$i.err")"
    done
   fi
  done
 done
done
