. /home/user/b9/env.sh; export CARGO_BUILD_JOBS=4 CARGO_TARGET_DIR=$D/relct
b() { cd $D/bis; git checkout -q --detach $1 || { echo "error: checkout"; exit 1; }; git ls-files 'crates/velt_vir/**/*.rs' 'crates/velt_sema/**/*.rs' | xargs touch; cargo build --release -p veltc --bin velt > $D/rel-$2.log 2>&1 && cargo build --release -p velt_support >> $D/rel-$2.log 2>&1 && mkdir -p $D/$2 && cp $D/relct/release/velt $D/relct/release/libvelt_support* $D/$2/ && echo "$2 $($D/$2/velt --version)" || { echo "error: $2"; grep -E "^error" -A8 $D/rel-$2.log | head -30; exit 1; }; }
l() { cd $D; python3 layout2.py $1 $2 $3; sed -i -E "s/0\.6\.0\+[0-9a-f]+/0.6.0+$4/" pk/$1/lib/targets/x86_64-unknown-linux-gnu/kit.stamp; python3 st.py $1 $D/$3; }
b d476e57ddc rbase; l base rbase tbase d476e57ddc
b a9fc3c67d8 rkw; l kw rkw tkw a9fc3c67d8; echo KWREADY
b 721356fdc3 rrx2; l rx2 rrx2 trx2 721356fdc3
cd $D/bis; git checkout -q claude/can-throw-once; echo FINISHED
