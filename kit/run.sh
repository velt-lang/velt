# run.sh <check|build> <off|always>
D=$B/meas; O=$S/cg2
f=$B/walk/examples/zz_hello.velt
printf '\n// %s\n' "$RANDOM$RANDOM" >> $f
a=($1 examples/zz_hello.velt); [ $1 = build ] && a+=(-o $D/out/cg-$2)
export UNITS=$2
# the arrays do not cross exec, so e.sh is sourced with PRE set
PRE=(valgrind --tool=callgrind --callgrind-out-file=$O/$1-$2.%p.out)
set -- map "${a[@]}"
. $D/e.sh
