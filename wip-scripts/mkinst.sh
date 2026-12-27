#!/bin/bash
# mkinst.sh <name> <veltc> <repo> [parts-from]
set -e
T=/home/user/inst/$1; R=/home/user/dl/velt-0.6.0-x86_64-unknown-linux-gnu; [ -e $T ] && { echo exists; exit 1; }
mkdir -p $T/bin $T/lib $T/share $T/packages/http-server; cp $2 $T/bin/veltc
(cd $3; tar c --exclude='*.test.velt' std) | tar x -C $T
cp -R $3/share/velt $T/share/velt; cp -R $3/packages/http-server/src $3/packages/http-server/package.velt $T/packages/http-server/
cp /home/user/tgt/units/release/libvelt_support.a $T/lib/; cp -R $R/lib/velt $R/lib/targets $T/lib/
export VELT_HOME=/home/user/inst/home_$1 VELT_ZIG=$(cat /home/user/zigpath); mkdir -p $VELT_HOME
for a in "hooks lib/hooks" "std-snapshot lib/std-snapshot" "std-unit lib/std-unit"; do set -- $a; echo "$1: "; VELT_BUILD_CACHE=off $T/bin/veltc cache $1 --out $T/$2 2>&1 | tail -2; done
