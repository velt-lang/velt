cd /home/user/wci; export VELT_BUILD_CACHE=off HOME=/home/user/rows/nt/hu VELT_HOME=/home/user/rows/nt/hu/velt
V=/home/user/wci/target/debug/velt-nt2; O=/home/user/rows/nt/pk; mkdir -p $O; rm -f $O/*
for p in app20000 app100000 cls/velt ifs ui60; do
 m=/home/user/rows/fk/$p/main.velt; k=$(echo $p | tr / _)
 for u in off 2; do VELT_UNITS=$u VELT_NOTES=$O/$k.$u timeout 900 $V check $m > $O/$k.$u.log 2>&1; echo "$k $u exit $?"; done
done
for p in packages/*; do k=$(basename $p); [ -d $p/src ] || continue
 for m in $(ls $p/src/*.velt $p/tests/*.velt 2>/dev/null | head -40); do VELT_UNITS=off VELT_NOTES=$O/pk.$k timeout 300 $V check $m >> $O/pk.$k.log 2>&1; done; echo "$k done"
done
S=/home/user/rows/sigx/sigx-452906f
for m in $(ls -d $S/examples/*/ $S/packages/*/ | head -60); do for e in main.velt src/main.velt src/index.velt; do [ -f $m$e ] && VELT_UNITS=off VELT_NOTES=$O/sigx timeout 300 $V check $m$e >> $O/sigx.log 2>&1; done; done
echo sigx done
cat $O/* 2>/dev/null | grep -a " same " | awk '{t[$1]+=$2;s[$1]+=$4;n[$1]++}END{for(k in t)print k,n[k],t[k],s[k]}'
