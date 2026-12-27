cd /home/user/w/r32/s
r(){ VELT_DEBUG_ALLOC=1 VELT_STD=$2 VELT_BUILD_STAMP=off VELT_BUILD_CACHE=off timeout 60 $1 run $3 2>&1 | grep -v "note:\|^ *-->\|^$" | tr '\n' '/' | cut -c1-150; }
for f in *.velt; do cp $f ${f%.velt}.ts; echo "$f | node $(node --experimental-strip-types ${f%.velt}.ts 2>&1 | tr '\n' '/' | cut -c1-60) | main $(r /home/user/w/target-m/debug/velt /home/user/branches/mainw/std $f) | pr $(r /home/user/w/target/debug/velt /home/user/branches/next/std $f)"; done
