# laynew.sh <name> <veltc> <std>: a layout with another compiler and std; hooks, generator host, snapshot, unit made by it
D=@WORK@; n=$1; cd $D; export VELT_ZIG=$(ls $D/zighome/cache/zig/*/*/zig); mkdir -p pk/$n/lib
for x in bin packages share; do cp -a pk/base/$x pk/$n/; done; cp $2 pk/$n/bin/veltc; mkdir pk/$n/std; (cd $3; find . -name '*.velt' ! -name '*.test.velt' | tar cf - -T -) | tar xf - -C pk/$n/std
for x in libvelt_support.a velt targets; do cp -a pk/base/lib/$x pk/$n/lib/; done; s=$(pk/$n/bin/veltc --version | sed -E 's/^velt [^ ]+ \(([0-9a-f]+).*/\1/'); sed -i -E "s/0\.6\.0\+[0-9a-f]+/0.6.0+$s/" pk/$n/lib/targets/*/kit.stamp
w() { VELT_BUILD_CACHE=off TMPDIR=$D/tmp pk/$n/bin/veltc cache $1 --out $D/pk/$n/lib/$2 > t1/lay-$n-$1.txt 2>&1; echo "$n $1 rc $?"; grep -E -A6 "error|ICE" t1/lay-$n-$1.txt | head -${3:-12}; }
w hooks hooks; w generator-host generate-host; w std-snapshot std-snapshot & w std-unit std-unit & wait; echo LAYDONE
