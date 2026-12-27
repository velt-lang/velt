# veltc's test programs of quarter $1 on 6c6b3f35ba: one line each in w/vt.log
cd $RV/px; export CARGO_TARGET_DIR=$RV/target2 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=4
[ "$(git rev-parse HEAD)" = 6c6b3f35ba6e46cad5a55bc45ee6a7ac67a64c8c ] || exit 9
args=$(sed 's/^/--test /' ../w/vt.$1 | tr '\n' ' ')
echo "quarter $1 start $(date -u +%T)" >> ../w/vt.log
timeout 7000 cargo test --workspace --no-fail-fast $args > ../w/vt-$1.txt 2>&1; echo "quarter $1 exit $? $(date -u +%T) $(grep -c '^test result: ok' ../w/vt-$1.txt) ok $(grep -c '^test result: FAILED' ../w/vt-$1.txt) failed" >> ../w/vt.log
