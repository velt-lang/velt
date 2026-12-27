. /home/user/b9/env.sh; export CARGO_BUILD_JOBS=4
until grep -qE "rowsend" $D/pgo3.out; do sleep 3; done
b() { cd $D/bis; git checkout -q --detach $1 || { echo "error: checkout"; exit 1; }; git ls-files 'crates/velt_vir/**/*.rs' 'crates/velt_sema/**/*.rs' | xargs touch; export CARGO_TARGET_DIR=$D/relct; cargo build --release -p veltc --bin velt > $D/rel-$2.log 2>&1 && cargo build --release -p velt_support >> $D/rel-$2.log 2>&1 && mkdir -p $D/$2 && cp $D/relct/release/velt $D/relct/release/libvelt_support* $D/$2/ && echo "$2 $($D/$2/velt --version)" || { echo "error: $2"; grep -E "^error" -A8 $D/rel-$2.log | head -30; exit 1; }; }
s=$(date +%s); b 51e2ebe3dc rb16; echo "$(( $(date +%s)-s )) s"; git checkout -q claude/can-throw-once
cd $D; python3 layout2.py b16 rb16 tb16; sed -i -E "s/0\.6\.0\+[0-9a-f]+/0.6.0+51e2ebe3dc/" pk/b16/lib/targets/x86_64-unknown-linux-gnu/kit.stamp; python3 st.py b16 $D/tb16; echo FINISHED
