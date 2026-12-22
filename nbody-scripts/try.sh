# try.sh <side> <prog> : cachegrind count of a program with $EXTRA clang flags
cd /home/user/b; s=$1; p=$2; t=$(mktemp -d); 
VELT_CLANG=/home/user/b/clang/clangx VELT_STD=${STD:-rows/$s/std} VELT_HOME=$t VELT_BUILD_CACHE=$t/cache ${VELT:-rows/target-$s/release/velt} build --release --backend llvm ${SRC:-rows/head/bench/$p.velt} -o $t/x 2>&1 | grep -v "^warning"
STDPORT_INPUTS=/home/user/b/rows/target-base/stdport-inputs VELT_THREADS=1 valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null $t/x 2>&1 >/dev/null| awk -v l="$s $p [$EXTRA]" '/refs/{print l, $NF}'
