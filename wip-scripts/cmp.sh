# cmp.sh <velt> <file>: whole and by the unit, twice (made, loaded): same errors?
v=$1 f=$2 n=$(basename $(dirname $1)); k=$n-$(echo $f | md5sum | cut -c1-8); cd $(dirname $f)
r() { env "$@" VELT_BUILD_STAMP=off VELT_HOME=/root/w/homes/cmp-$n VELT_BUILD_CACHE=/root/w/homes/cmp-$n/bc VELT_STD=/root/w/reb/std $v build $(basename $f) --emit obj -o /tmp/$k.o 2>&1; echo "rc $?"; }
r VELT_UNITS=off > /tmp/$k.w; r VELT_UNITS=2 VELT_UNITS_DISK=/root/w/homes/cmp-disk-$n VELT_UNITS_MAKE=1 > /tmp/$k.u
r VELT_UNITS=always VELT_UNITS_SAY=1 VELT_CACHE_WARM=off VELT_UNITS_DISK=/root/w/homes/cmp-disk-$n > /tmp/$k.a
echo "$n $(basename $f): $(tail -1 /tmp/$k.w), state refusals $(grep -c 'module state:' /tmp/$k.w), by the unit $(cmp -s /tmp/$k.w /tmp/$k.u && echo same || echo DIFFERENT); always: $(tail -1 /tmp/$k.a) refusals $(grep -c 'module state:' /tmp/$k.a) $(grep -oE 'whole-program[^,]{0,70}' /tmp/$k.a | head -1)"
