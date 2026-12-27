# fresh.sh <out> side=tree...: named benchmarks, a new empty cache for every build, the same program path
cd /home/user/w/inl; out=$1; shift; mkdir -p $out; for k in $K; do for st in "$@"; do n=${st%=*}; t=${st#*=}; c=$(mktemp -d /home/user/w/inl/fc.XXXXXX)
VELT_ZIG=$(cat /home/user/w/zig.path) VELT_STD=/home/user/branches/$t/std VELT_HOME=$c VELT_BUILD_CACHE=$c/c $ENVX /home/user/w/bin-$n/velt build --release --backend cranelift /home/user/branches/zmain/bench/$k.velt -o $PWD/$out/$k-$n > $out/$k-$n.log 2>&1 || echo "$k $n FAILED"
case "$c" in /home/user/w/inl/fc.??????) rm -r -- "$c";; esac
echo "$k $n $(VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=yes --cachegrind-out-file=/dev/null $out/$k-$n 2>&1 >/dev/null | awk '/I +refs/{i=$NF} /D +refs/{sub(/.*refs: */,"");d=$1} END{print i,d}')"; done; done
