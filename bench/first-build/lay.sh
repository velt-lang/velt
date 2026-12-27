# lay.sh <name> <compiler dir> <tree>
D=/home/user/b9; cd $D; export TMPDIR=$D/tmp VELT_ZIG=$(ls $D/zighome/cache/zig/*/*/zig)
python3 layout2.py $1 $2 $3; s=$(pk/$1/bin/veltc --version | sed -E "s/^velt [^ ]+ \(([0-9a-f]+).*/\1/"); sed -i -E "s/0\.6\.0\+[0-9a-f]+/0.6.0+$s/" pk/$1/lib/targets/x86_64-unknown-linux-gnu/kit.stamp; pk/$1/bin/veltc --version; pk/$1/bin/velt --version; echo LAID
