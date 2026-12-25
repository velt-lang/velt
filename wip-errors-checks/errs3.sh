# errs2.sh <sha>: the new rules are the default there: std in debug, then --release of std and lang through LLVM; reds once more alone
H=$1; N=/home/user/branches/next; T=/home/user/build/next; L=/home/user/runner/logs6; mkdir -p $L; R=/home/user/runner
export CARGO_TARGET_DIR=$T CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 VELT_STD=$N/std VELT_ZIG=$(cat $R/zig.path) LC_ALL=C.UTF-8
cd $N && git checkout -q --detach $H || { echo "ERRS no $H"; exit 1; }; git ls-files 'crates/**/*.rs' 'crates/**/build.rs' | while read -r f; do touch "$f"; done
s=$(date +%s); cargo build --workspace > $L/build.log 2>&1 && cargo test --workspace --test golden --no-run >> $L/build.log 2>&1; e=$?; echo "ERRS $H build EXIT $e after $(( $(date +%s)-s )) s"; [ $e = 0 ] || exit 1
cfg() { C=/home/user/build/cfg/$1; mkdir -p $C/cache $C/home $C/tmp; unset VELT_COMMON_ERRORS; export VELT_BUILD_CACHE=$C/cache VELT_HOME=$C/home TMPDIR=$C/tmp VELT_GOLDEN_WORK=$C/work; }
run() { cfg $1; local s=$(date +%s); cargo test --workspace --test golden -- --nocapture > $L/$2.log 2>&1; local e=$?; python3 $R/classify.py $L/$2.log > $L/$2.reds; echo "ERRS $H $2 rc=$e $(( $(date +%s)-s )) s, $(grep -a '^golden: [0-9]* files' $L/$2.log | cut -d, -f1-2): $(cut -f1 $L/$2.reds | sort | uniq -c | tr -s ' ' | tr '\n' ';')"; }
again() { cat $L/$1-*.reds | cut -f2 | sort -u > $L/$1.list; [ -s $L/$1.list ] || return; unset VELT_GOLDEN VELT_GOLDEN_SHARD; export VELT_GOLDEN_FILE=$L/$1.list; run new $1.again; unset VELT_GOLDEN_FILE; }
bash /home/user/runner/seg3.sh $H
ulimit -v 12582912
export VELT_GOLDEN_MODES=debug; for i in $(seq 1 6); do export VELT_GOLDEN=golden/std/ VELT_GOLDEN_SHARD=$i/6; run new std-$i; done; again std
export VELT_GOLDEN_MODES=release VELT_GOLDEN_LLVM=all; for i in $(seq 1 16); do export VELT_GOLDEN=golden/lang/ VELT_GOLDEN_SHARD=$i/16; run new rellang-$i; done; again rellang
echo "ERRS $H ALL DONE"
