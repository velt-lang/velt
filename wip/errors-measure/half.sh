# half.sh <tree> <velt> <list> <out> <jobs>: one compiler's side: exit code and checksums of code and messages, a line a program
tree=$1; velt=$2; list=$3; out=$4; mkdir -p $out/h $out/t; : > $out/result; export tree velt out VELT_STD=$tree/std VELT_ZIG=$(cat ${W:-$HOME/w}/zig.path)
one(){ k=$(echo "$1" | tr / _); cd $tree; r=0; VELT_HOME=$out/h timeout 300 $velt build --release --emit=vir "$1" > $out/t/$k.v 2> $out/t/$k.e || r=$?; echo "$1 $r $(stat -c%s $out/t/$k.v) $(md5sum < $out/t/$k.v | cut -c1-32) $(md5sum < $out/t/$k.e | cut -c1-32)" >> $out/result; rm $out/t/$k.v $out/t/$k.e; }
export -f one; xargs -a $list -P $5 -I{} bash -c 'one "$1"' _ {}; sort -o $out/result $out/result; echo "HALFDONE $(wc -l < $out/result) of $(wc -l < $list)"
