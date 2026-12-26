# icf.sh <name> <tree>: the page's objects (cache) linked again with folding of equal functions
W=${W:-$HOME/w}; n=$1; T=${B:-$HOME/branches}/$2; O=$W/def-$n; cd $W/sigx-$n || cd $W/sigx-szn
for m in plain icf; do export ICFLOG=$W/icf/$n-$m.args ICFX=; rm -f $ICFLOG; [ $m = icf ] && export ICFX="-Wl,--icf=all"
PATH=$W/icf:$PATH VELT_ZIG=$(cat $W/zig.path) VELT_STD=$T/std VELT_HOME=$O/home VELT_BUILD_CACHE=$O/cache $W/bin-$n/velt build --release check/hot.tsx -o $O/hot-$m > $O/$m.log 2>&1; echo "$n $m exit $? links $(wc -l < $ICFLOG) file $(stat -c%s $O/hot-$m) text $((16#$(readelf -SW $O/hot-$m | sed 's/\[ *[0-9]*\]//' | awk '$1==".text"{print $5}')))"; done
