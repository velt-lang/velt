# js.sh: precheck of branches/onmain at its HEAD, then its suites; each program's result is kept, a new start goes on
W=/home/user/w; L=$W/logs; cd /home/user/branches/onmain; H=$(git rev-parse --short=10 HEAD); R=$L/js.$H; touch $R; mkdir -p $L/js
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=false CARGO_TARGET_DIR=$W/target VELT_ZIG=$(cat $L/zig.path) RUSTUP_TOOLCHAIN=1.99.0-x86_64-unknown-linux-gnu PATH=$W/wt:$PATH
grep -q "^precheck 0" $R || { bash $W/pcv.sh > $L/pcv.out 2>&1; head -1 $L/pcv.out >> $R; echo "$(head -1 $L/pcv.out)"; grep -E "^test .*FAILED|^error" $L/pcv.out; }
grep -q "^precheck 0" $R || exit 1
echo "PUSHABLE $H"
for c in velt_vir velt_opt velt_codegen_cl velt_common velt_sema; do
  cargo test -j 3 -p $c --no-run > $L/js/build.$c 2>&1 || { echo "build $c red"; grep "^error" -A5 $L/js/build.$c | head; continue; }
  grep -o '(/[^)]*)' $L/js/build.$c | tr -d '()' | grep /deps/ | sort -u | sed "s/^/$c /"
done > $L/js/bins
one(){ c=$1; b=$2; n=$(basename $b); grep -q "^$n exit" $R && exit; cd /home/user/branches/onmain/crates/$c; CARGO_MANIFEST_DIR=$PWD timeout 3000 $b --test-threads=2 > $L/js/$n.log 2>&1; e=$?; echo "$n exit $e $(awk '/^test result/{print $4"+"$6}' $L/js/$n.log)" >> $R; [ $e = 0 ] || { echo "RED $n $e"; grep -E "^test .*FAILED|panicked" $L/js/$n.log | head -5; }; }
export -f one; export R L
xargs -P2 -n2 bash -c 'one $0 $1' < $L/js/bins
echo "programs $(wc -l < $L/js/bins), through $(grep -c ' exit 0' $R), red $(grep ' exit ' $R | grep -vc ' exit 0')"
cargo test -j 3 --workspace --test reload > $L/js/reload.log 2>&1; echo "reload exit $?"; grep -E "FAILED|panicked|^error" $L/js/reload.log | head; tail -2 $L/js/reload.log
for c in velt_vir velt_opt velt_codegen_cl velt_common velt_sema; do cargo test -j 3 -p $c --doc 2>&1 | grep "test result" | sed "s/^/doc $c /"; done
date -u +%T; df -h /home | tail -1
