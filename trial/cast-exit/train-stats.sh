set -euo pipefail
B=$PWD
cd "$B"
unset VELT_THREADS
export VELT_CACHE_WARM=off
date -u
for s in train candidate; do
 cd "$B/$s"
 for p in w_castslot w_casthot w_anyslot any_subclass_calls; do
  for back in cranelift llvm; do
    n=$p-$back
    export VELT_STD="$PWD/std" VELT_HOME="$PWD/home-$n"
    timeout -k 10 220 ./velt build --release --backend "$back" "$B/in/$p.velt" -o "$n" > "$n-build.log" 2>&1 || { tail -12 "$n-build.log"; exit 1; }
    if grep -Ei 'pinned zig|debug build of the runtime|ICE:|debug-alloc' "$n-build.log"; then exit 1; fi
    timeout -k 5 30 "$ICOUNT" "./$n" > "$n-count.out" 2> "$n-count.err"
    cmp "../old/$n-count.out" "$n-count.out"
    echo "$s $n" "$(cat "$n-count.err")" "$(size -A "$n" | grep '^\.text ')" "$(stat -c %s "$n")"
    grep -qE '^icount [0-9]+ instructions$' "$n-count.err"
  done
 done
done
date -u
