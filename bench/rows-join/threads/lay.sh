# lay.sh <name> <compiler dir> <tree> <sha10>: the compiler as the package has it, and which linker it starts
D=/home/user/b9; cd $D; export TMPDIR=$D/tmp VELT_ZIG=$(ls $D/zighome/cache/zig/*/*/zig)
python3 layout2.py $1 $D/$2 $D/$3; s=$(pk/$1/bin/veltc --version | sed -E "s/^velt [^ ]+ \(([0-9a-f]+).*/\1/"); sed -i -E "s/0\.6\.0\+[0-9a-f]+/0.6.0+$s/" pk/$1/lib/targets/x86_64-unknown-linux-gnu/kit.stamp; cat pk/$1/lib/targets/x86_64-unknown-linux-gnu/kit.stamp; pk/$1/bin/veltc --version; pk/$1/bin/velt --version
python3 st.py $1 $D/$3; ls -la pk/$1/bin pk/$1/lib/hooks/* pk/$1/lib/std-unit pk/$1/lib/std-snapshot | head -40; echo LAID
