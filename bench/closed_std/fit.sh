# fit.sh <variant> <list>: cut, lower all programs, keep what lowering refuses, until none is refused
D=/home/user/b9; cd $D; for i in $(seq 12); do cp keep.txt keep.prev; python3 cut.py tip/std cs/$1 $2 keep.txt > t1/cut-$1.txt; bash vir.sh $D/rj/velt $D/cs/$1 $1 $3 > t1/fit-$1.txt
n=$(cat t1/$1$3-*.err | grep -oE '`std/[a-z_0-9/]+::\w+`: ' | sort -u | sed -E 's/`std\/(.*)::(\w+)`: /\1.velt:\2/'); [ -z "$n" ] && break; grep -qxFf <(echo "$n") keep.prev && break; echo "$n" | tee -a keep.txt; done; cat t1/cut-$1.txt t1/fit-$1.txt
