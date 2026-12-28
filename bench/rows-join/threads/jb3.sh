# jb3.sh <name>: the trial, built incrementally, laid out as a package of its own (its std unit is its own)
cd /home/user/b9; [ -e pk/$1 ] && { echo "pk/$1 is there"; exit 1; }
cd joint; export CARGO_BUILD_JOBS=4 CARGO_TARGET_DIR=/home/user/b9/reljt CARGO_INCREMENTAL=1 RUSTC_WRAPPER= CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=64 CARGO_PROFILE_RELEASE_DEBUG=line-tables-only
(cargo build --release -p veltc --bin velt && cargo build --release -p velt_support) > ../rel-$1.log 2>&1 || { grep -E "^error" -A8 ../rel-$1.log | head -40; exit 1; }
cd ..; mkdir -p r-$1; cp reljt/release/velt reljt/release/libvelt_support* r-$1/; time bash lay.sh $1 r-$1 joint > out/lay-$1.txt 2>&1; tail -1 out/lay-$1.txt; ls -la pk/$1/lib/std-unit; echo JB3END
