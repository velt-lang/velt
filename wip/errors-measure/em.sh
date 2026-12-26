n=$1; T=${B:-$HOME/branches}/$2; f=$3; o=$4; shift 4
VELT_ZIG=$(cat ${W:-$HOME/w}/zig.path) VELT_STD=$T/std VELT_HOME=${W:-$HOME/w}/inl/h-$n VELT_BUILD_CACHE=${W:-$HOME/w}/inl/h-$n/c VELT_PREBUILT_HOOKS=0 VELT_STD_OBJECT=0 VELT_UNITS=0 ${W:-$HOME/w}/bin-$n/velt build "$@" $f $( [ "$o" = - ] && echo --emit vir || echo -o $o)
