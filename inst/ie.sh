# ie.sh <root> <name>: environment of an install
unset VELT_STD VELT_SUPPORT_LIB VELT_BUILD_STAMP VELT_LOWER_PROFILE VELT_UNITS
export T=$1 VELT_HOME=/home/user/b/inst/home_$2 VELT_BUILD_CACHE=/home/user/b/inst/cache_$2 VELT_ZIG=$(cat /home/user/b/zigpath)
mkdir -p $VELT_HOME
