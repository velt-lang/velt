S=$S; . $S/env.sh; D=$B/meas; H=x86_64-unknown-linux-gnu
cd $B/walk
for p in "list2 bd93ae6ce6" "k 85779e252f"; do set -- $p
 git checkout -q --detach $2 || exit 1
 (export CARGO_TARGET_DIR=/home/user/vb/rel; cargo build --release -p veltc -p velt_support -p velt_link --bins 2>&1 | tail -1; cargo build --release -p velt_support 2>&1 | tail -1)
 mkdir -p $D/bin/$1; cp /home/user/vb/rel/release/{velt,libvelt_support.a} $D/bin/$1/
 o=$D/pk/$1; [ -e $o ] || { python3 $S/ed/layout.py $1 $D/bin/$1 $PWD >/dev/null; /home/user/vb/rel/release/velt-kit build --target $H --lld $o/lib/velt/lld --out $o/lib/targets/$H >/dev/null; }
 for w in "hooks hooks" "generator-host generate-host" "std-snapshot std-snapshot"; do set -- $1 $2 $w; VELT_BUILD_CACHE=off $o/bin/veltc cache $3 --out $o/lib/$4 2>&1 | tail -1 | cut -c1-120; done
 $o/bin/veltc --version; cat $o/lib/targets/$H/kit.stamp
done
