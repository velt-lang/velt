# rows.sh "<dirs with velt, libvelt_support*, std>": instructions of `velt build` (cachegrind, clang not followed) and sizes, debug and release;
# of the release program its own instructions, blocks and output. Needs valgrind and VELT_ZIG (the pinned zig).
H=$(cd "$(dirname "$0")" && pwd); G=${ROWS_WORK:-/tmp/rows}; mkdir -p $G; ulimit -c 0; export H G VELT_BUILD_CACHE=off VELT_BUILD_STAMP=off VELT_PREBUILT_HOOKS=0
echo 'console.log("hi");' > $G/hello.velt; python3 $H/gen.py closures 50 > $G/closures50.velt; python3 $H/gen.py types 50 > $G/types50.velt; python3 $H/gen.py types 200 > $G/types200.velt; python3 $H/gen_ui.py 20 > $G/ui20.velt; cp $H/../../bench/compile/iter_helpers.velt $G/iter.velt
one() { p=$1; c=$2; m=$3; n=$(basename $c); export VELT_STD=$c/std VELT_HOME=$G/h-$p-$n$m; o=$G/$p$m-$n
 i=$(timeout 1800 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null $c/velt build $m $G/$p.velt -o $o 2>&1 | tee $o.log | sed -n 's/.*I *refs: *//p' | tail -1 | tr -d ,)
 r="$p ${m:---debug} $n build ${i:-0} size $(stat -c %s $o 2>/dev/null || echo 0)"
 [ -n "$m" ] && r="$r run $(VELT_THREADS=1 timeout 600 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null $o 2>&1 >$o.out | sed -n 's/.*I *refs: *//p' | tr -d ,) out $(md5sum < $o.out | cut -c1-6)"
 echo "$r"; grep -h "can't be used\|debug build of the runtime" $o.log; }
export -f one
for p in hello closures50 types50 types200 ui20 iter; do for c in $1; do echo "one $p $c ''"; echo "one $p $c --release"; done; done | xargs -P ${ROWS_JOBS:-3} -I{} bash -c "{}" | sort
echo ROWS-END
