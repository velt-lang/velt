cd /home/user/w/hs
c(){ VELT_STD=$2 VELT_BUILD_STAMP=off VELT_BUILD_CACHE=off $1 check $3 2>&1 | grep -m1 "error:" | cut -d: -f4- | cut -c1-60; }
for f in *.velt; do m=$(c /home/user/w/target-m/debug/velt /home/user/branches/mainw/std $f); o=$(c /home/user/w/target-base/debug/velt /home/user/branches/onmain/std $f); [ "$m" == "$o" ] && z= || z="   <<<<"; echo "$f | ${m:-ok} | ${o:-ok}$z"; done
