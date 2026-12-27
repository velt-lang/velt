. /home/user/b9/env.sh; N=$1; export HOME=$D/h-$N VELT_CACHE_WARM=on; V=$D/pk/$N/bin; mkdir -p $HOME
export ZZ=1; cd $D/T/h1/examples
[ -d $D/h-$N-w ] || { VELT_CACHE_WARM=off $V/velt cache warm 2>&1 | tail -1; cp -a $HOME $D/h-$N-w; }
$V/velt cache warm-packages 2>&1 | tail -30
VELT_CACHE_WARM=off
for p in http_hello regex_server todo_api; do $V/velt build $p.velt -o $D/tr/$p --timings 2>&1 | grep -E "^velt-units|total|functions from|^velt: (sema|lower)|pass" | grep -v "looked\|took"; done
