# mk3.sh <new install> <veltc> <repo>: t15's layout with a compiler and the std of its own tree
N=$1; B=/home/user/b/inst; T=$B/$N; [ -e $T ] && { echo exists; exit 1; }
mkdir -p $T/bin $T/lib $T/packages/http-server; cp $2 $T/bin/veltc; cp -R $3/std $T/std; find $T/std -name '*.test.velt' -delete; cp -R $B/t15/share $T/; cp -R $3/packages/http-server/src $3/packages/http-server/package.velt $T/packages/http-server/; cp $B/t15/lib/libvelt_support.a $T/lib/; cp -R $B/t15/lib/velt $B/t15/lib/targets $T/lib/; . $B/ie.sh $T $N
for a in "hooks lib/hooks" "generator-host lib/generate-host" "std-snapshot lib/std-snapshot" "std-unit lib/std-unit"; do set -- $a; VELT_BUILD_CACHE=off $T/bin/veltc cache $1 --out $T/$2 2>&1 | tail -1; done
