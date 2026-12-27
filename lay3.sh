# lay2.sh <worktree> <cargo dir> <profile dir> <out>: a toolchain as scripts/package.sh lays it out (without WebAssembly), with 0.6.0's lld and kit
. /home/user/r/env.sh; unset VELT_STD VELT_SHARE; W=$R/$1; T=$R/$2/$3; O=$4; P=$R/v6/dl/velt-0.6.0-x86_64-unknown-linux-gnu; set -e; [ ! -e $O ]
mkdir -p $O/bin $O/lib $O/share/velt/warm; cp $T/velt $O/bin/veltc; cp $R/keep/libvelt_support.a $O/lib/; cp -r $W/std $O/std; :
cp -r $W/share/velt/templates $O/share/velt/; for p in $(grep -v '^#' $W/share/velt/warm/programs.txt); do cp $W/share/velt/warm/$p $O/share/velt/warm/; done
export VELT_BUILD_CACHE=off; $O/bin/veltc cache hooks --out $O/lib/hooks; $O/bin/veltc cache generator-host --out $O/lib/generate-host; $O/bin/veltc cache std-snapshot --out $O/lib/std-snapshot; $O/bin/veltc cache std-unit --out $O/lib/std-unit --package http-server=$W/packages/http-server
unset VELT_BUILD_CACHE; cp -r $P/lib/velt $P/lib/targets $O/lib/; sed -i "s/0.6.0+3282544/0.6.0+$(git -C $W rev-parse --short=10 HEAD)/" $O/lib/targets/*/kit.stamp
VELT_BUILD_CACHE=$R/hr/ccli $O/bin/veltc build $W/packages/velt-cli/src/main.velt -o $O/bin/velt; echo LAID $O
