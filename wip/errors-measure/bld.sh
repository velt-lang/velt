# bld.sh <tree> <name>: a release compiler without LTO of a tree, with the release runtime beside it
W=${W:-$HOME/w}; T=${B:-$HOME/branches}/$1; n=$2; s=$(date +%s); cd $T || exit 1
export CARGO_INCREMENTAL=0 RUSTC_WRAPPER= VELT_ZIG=$(cat $W/zig.path) CARGO_BUILD_JOBS=4 CARGO_TARGET_DIR=$W/t-m1
[ "$3" = keep ] || git ls-files 'crates/**/*.rs' 'std/**' | xargs touch
CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_OPT_LEVEL=1 cargo build --release -p veltc --bin velt > $W/build-$n.log 2>&1 || { grep -E '^error' -A8 $W/build-$n.log | head -30; echo "BLD $n FAILED"; exit 1; }
CARGO_TARGET_DIR=$W/rt-m1 cargo build --release -p velt_support >> $W/build-$n.log 2>&1 || { echo "BLD $n FAILED runtime"; exit 1; }
mkdir -p $W/bin-$n; cp $W/t-m1/release/velt $W/bin-$n/; cp $W/rt-m1/release/libvelt_support* $W/bin-$n/; echo "BLD $n ok $(( $(date +%s)-s )) s"
