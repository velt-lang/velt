# ir.sh <binary> <scenario>: instructions of one render more
f(){ valgrind --tool=cachegrind --cache-sim=no --cachegrind-out-file=/dev/null $1 /dev/shm/ir$$.html calls $2 0 $3 2>&1 | grep 'I *refs' | awk '{gsub(",","",$NF);print $NF}'; }
a=$(f $1 $2 1); b=$(f $1 $2 2); echo "$(basename $1) $2 $((b-a))"
