# the page on a head with default settings against the base's (def-szo): bytes by section, instructions of table and deep. pgA.sh <name> <tree>
W=${W:-$HOME/w}; n=$1; T=${B:-$HOME/branches}/$2; O=$W/def-$n; mkdir -p $O/{cache,home}; D=$W/sigx-$n; [ -d $D ] || cp -a $W/sigx-szn $D; cd $D
for m in fill use; do if [ $m = fill ]; then export VELT_PREBUILT_HOOKS=fill; else unset VELT_PREBUILT_HOOKS; fi
VELT_ZIG=$(cat $W/zig.path) VELT_STD=$T/std VELT_HOME=$O/home VELT_BUILD_CACHE=$O/cache VELT_STD_OBJECT_STATS=1 timeout 1800 $W/bin-$n/velt build --release check/hot.tsx -o $O/hot-$m > $O/$m.log 2>&1; echo "$n $m exit $? objects found $(grep -c 'object found' $O/$m.log) missing $(grep -c 'no object' $O/$m.log)"; done
for s in szo $n; do echo "$s file $(stat -c%s $W/def-$s/hot-use) $(readelf -SW $W/def-$s/hot-use | sed 's/\[ *[0-9]*\]//' | awk '$1==".text"||$1==".rodata"||$1==".eh_frame"||$1==".gcc_except_table"||$1==".data.rel.ro"{print $1, $5}' | while read a b; do echo -n "$a $((16#$b)) "; done)"; done
ulimit -S -s 262144; export VELT_THREADS=1; ir(){ valgrind --tool=cachegrind --cache-sim=yes --main-stacksize=268435456 --cachegrind-out-file=/dev/null $W/def-$1/hot-use $2 $3 2>&1 >$W/cnt3/d-$1-$2-$3 | awk '/I +refs/{i=$NF} /D +refs/{sub(/.*refs: */,"");d=$1} END{gsub(",","",i);gsub(",","",d);print i,d}'; }
for r in "table 2 6" "deep 5 15"; do set -- $r; for s in szo $n; do (ir $s $1 $2 > $W/cnt3/r-$s-$1-a) & (ir $s $1 $3 > $W/cnt3/r-$s-$1-b) & done; wait; python3 -c "
import sys
g=lambda s,x:[int(v) for v in open(f'$W/cnt3/r-{s}-$1-{x}').read().split()]
d=$3-$2; o=[(b-a)/d for a,b in zip(g('szo','a'),g('szo','b'))]; h=[(b-a)/d for a,b in zip(g('$n','a'),g('$n','b'))]
print('$1 instructions %d -> %d %+.2f %%, memory accesses %d -> %d %+.2f %%'%(o[0],h[0],(h[0]/o[0]-1)*100,o[1],h[1],(h[1]/o[1]-1)*100))"; cmp -s $W/cnt3/d-szo-$1-$3 $W/cnt3/d-$n-$1-$3 && echo "  same output" || echo "  OUTPUT DIFFERS"; done; echo PGADONE
