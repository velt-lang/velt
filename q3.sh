. /home/user/r/env.sh; unset VELT_STD; export CARGO_TARGET_DIR=$R/targetrev CARGO_BUILD_JOBS=2
cd $R/wbg; git ls-files 'crates/**' | xargs touch -c
cargo test -p vpm --lib with_std 2>&1 | grep -E '^test |^error|test result' -A5 | head -20
cargo nextest run --no-fail-fast -p veltc --test units_packages_by_default > ../logs/sw2.log 2>&1; echo "DEFAULT"; grep -hE '^\s+(FAIL|TIMEOUT|PASS|Summary)|^error' -A6 ../logs/sw2.log | head -30
