export W=/home/user/branches/join
export CARGO_TARGET_DIR=/home/user/b/tj CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 VELT_GOLDEN_WORK=/home/user/b/golden-j VELT_STD=$W/std
export RUSTUP_TOOLCHAIN=$(cd $W && rustup show active-toolchain | cut -d' ' -f1)
cd $W
