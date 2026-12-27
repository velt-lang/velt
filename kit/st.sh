D=$B/meas
f=$B/walk/examples/zz_hello.velt
printf '\n// %s\n' "$RANDOM$RANDOM" >> $f
a=($1 examples/zz_hello.velt); [ $1 = build ] && a+=(-o $D/out/cg-$2)
export UNITS=$2
PRE=(strace -f $3 -o $S/cg2/st-$1-$2.$4)
set -- map "${a[@]}"
. $D/e.sh
