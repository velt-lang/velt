# debug sweep of s817's branch, shards given; one line each in w/es.log
cd $RV/px; export CARGO_TARGET_DIR=$RV/target2 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_BUILD_JOBS=3
export VELT_DEBUG_ALLOC=1 VELT_GOLDEN_STRICT=1
[ "$(git rev-parse HEAD)" = 6c6b3f35ba6e46cad5a55bc45ee6a7ac67a64c8c ] || exit 9
for s in "$@"; do
  VELT_GOLDEN_SHARD=$s/16 timeout 2400 cargo test --workspace --test golden > ../w/es-$s.txt 2>&1; c=$?
  echo "$s/16 exit $c $(date -u +%T) $(grep -hE '^(golden:|test result|FAIL|  FAIL|error)|passed|skipped|differ|leak' ../w/es-$s.txt | cut -c1-200 | tail -4 | tr '\n' '|')" | tee -a ../w/es.log
done
