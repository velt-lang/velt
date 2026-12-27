. /home/user/b9/env.sh; N=$1; V=$D/pk/$N/bin; export HOME=$D/tmp/st-$$ VELT_CACHE_WARM=off
[ -d $D/h-$N-w ] || { mkdir -p $D/h-$N-w; HOME=$D/h-$N-w $V/velt cache warm >/dev/null 2>&1; }
cp -a $D/h-$N-w $HOME; cd $D/T/h1/examples; $V/velt install >/dev/null 2>&1
mkdir -p $D/tmp/sd; P=$(pwd)
one(){ b=$(date +%s%N); env "${@:2}" VELT_COUNTED_START=off VELT_BUILD_STAMP=off nice -n 19 $V/velt cache warm-package $P http-server $D/tmp/sd $1 >/dev/null 2>&1; echo "$1 exit $? $((($(date +%s%N)-b)/1000000)) ms"; }
for j in 2 4; do echo "jobs $j"; U=$(ls -d $HOME/.velt/build-cache/v*/std-unit); one unit VELT_JOBS=$j VELT_UNITS=2 VELT_UNITS_PACKAGES=1 VELT_UNITS_DISK=$U VELT_UNITS_MAKE=1; for s in plain all native-plain native-all; do one $s VELT_JOBS=$j; done; rm -r $HOME; cp -a $D/h-$N-w $HOME; done
