W=/home/user/w
export PATH=$W/bin:$PATH CARGO_TARGET_DIR=$W/target CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=line-tables-only VELT_STD=$W/tip/std
[ -f $W/zigpath ] && export VELT_ZIG=$(cat $W/zigpath)
