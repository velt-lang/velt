# fk.sh <program dir> <main> <units off|auto> [env...]
export HOME=/home/user/rows/hfk VELT_HOME=/home/user/rows/hfk/velt TMPDIR=/home/user/rows/tmp VELT_STD=/home/user/wfk/std VELT_ZIG=/home/user/zighome/cache/zig/0.17.1/zig-x86_64-linux-0.17.1/zig VELT_CACHE_WARM=off
mkdir -p $VELT_HOME; d=$1; m=$2; export VELT_UNITS=$3; shift 3
cd $d; env VELT_BUILD_CACHE=off VELT_UNITS_SAY=1 VELT_SEMA_TIMINGS=1 "$@" /home/user/wfk/target/release/velt check -v $m 2>&1; echo "exit $?"
