# sub.sh file.ll [prog]: head's build of prog with the program's IR replaced
cd /home/user/b; t=$(mktemp -d); f=$(realpath $1); p=${2:-nbody}
SUBST=$f VELT_CLANG=/home/user/b/clang/clangs VELT_STD=rows/head/std VELT_HOME=$t VELT_BUILD_CACHE=$t/cache rows/target-head/release/velt build --release --backend llvm rows/head/bench/$p.velt -o $t/x 2>&1 | grep -v "^warn"
VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null $t/x 2>&1 >$t/o | awk -v l="$(basename $f) [$EXTRA]" '/refs/{print l, $NF}'; md5sum < $t/o | cut -c1-8
