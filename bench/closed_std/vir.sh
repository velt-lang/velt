# vir.sh <velt> <std> <tag> [--release]: functions and lines of VIR per program, and how many functions are stubs
D=/home/user/b9; cd $D/programs/head; for p in hello wordfreq regex readfile; do
VELT_HOME=$D/t1/v-$3-$p VELT_STD=$2 VELT_PREBUILT_HOOKS=${HK:-0} VELT_UNITS=off VELT_ZIG=$(ls $D/zighome/cache/zig/*/*/zig) timeout 200 $1 build $4 --emit=vir $p.velt > $D/t1/$3$4-$p.vir 2> $D/t1/$3$4-$p.err & done; wait
for p in hello wordfreq regex readfile; do f=$D/t1/$3$4-$p; echo "$3$4 $p: functions $(grep -cE '^(export |internal |pub )?(fn|func|function|define)\b' $f.vir) lines $(wc -l < $f.vir) stubs $(grep -c 'call.*abort' $f.vir) $(grep -m2 -A2 -E 'error|ICE' $f.err | tr '\n' ' ')"; done
