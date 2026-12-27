# laycut.sh <name>: pk/base with the cut std cs/<name>; its hooks' objects, snapshot and unit made anew by the same compiler
D=/home/user/b9; n=$1; cd $D; export VELT_ZIG=$(ls $D/zighome/cache/zig/*/*/zig); mkdir -p pk/$n
for x in bin packages share; do cp -a pk/base/$x pk/$n/; done; cp -a cs/$n pk/$n/std; mkdir pk/$n/lib
for x in libvelt_support.a velt targets generate-host; do cp -a pk/base/lib/$x pk/$n/lib/; done
for w in hooks std-snapshot std-unit; do VELT_BUILD_CACHE=off TMPDIR=$D/tmp timeout 280 pk/$n/bin/veltc cache $w --out $D/pk/$n/lib/$w > t1/lay-$n-$w.txt 2>&1; echo "$n $w rc $?"; tail -n 3 t1/lay-$n-$w.txt; done; du -sh pk/$n/lib/*
