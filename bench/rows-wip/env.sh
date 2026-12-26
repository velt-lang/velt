D=/home/user/b9; cd $D/tip
export CARGO_TARGET_DIR=$D/target CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=line-tables-only VELT_STD=$D/tip/std VELT_HOME=$D/home TMPDIR=$D/tmp
export VELT_ZIG=$(bash scripts/fetch-zig.sh $D/zighome)
