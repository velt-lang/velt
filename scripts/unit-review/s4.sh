# s4.sh <args to cargo>: cargo in src4 with a target dir of its own
cd $RV/src4; export CARGO_TARGET_DIR=$RV/target CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=4 VELT_ZIG=$RV/mem/zigx/ziglang/zig VELT_HOME=$RV/home/ej
exec cargo "$@"
