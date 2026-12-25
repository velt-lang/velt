# seg3.sh <sha>: the catchPanic sequence and my short programs on the built head
H=$1; R=/home/user/runner; C=$R/er/seg-$H; mkdir -p $C/cache $C/home $C/w; cd $C/w; export VELT_STD=/home/user/branches/next/std VELT_ZIG=$(cat $R/zig.path) VELT_DEBUG_ALLOC=1 VELT_HOME=$C/home
V=/home/user/build/next/debug/velt; o=""
for f in ch cg cf cp0 catch_panic_join_order cp0; do VELT_BUILD_CACHE=$C/cache VELT_PREBUILT_HOOKS=fill timeout 60 $V run ../../$f.velt > out 2> err; o="$o $f=$?"; done; echo "ERRS $H prebuilt sequence:$o"
o=""; for f in s1 s2 pm_a pm_e sw2 rq; do timeout 60 $V run ../../$f.velt > $f.out 2> $f.err; o="$o $f=$?($(tr '\n' ' ' < $f.out | cut -c1-60))$(grep -aoE -m1 'ICE.{0,60}' $f.err)"; done; echo "ERRS $H short programs:$o"
bash /home/user/runner/er/all.sh $H
