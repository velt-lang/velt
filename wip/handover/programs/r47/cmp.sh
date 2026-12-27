cd /home/user/w/r47; touch cmp.res
for f in s/*.velt; do for u in off on; do grep -q "^$f $u " cmp.res && continue
a=$(VELT_STD=/home/user/branches/next/std VELT_STD_UNITS=$u VELT_BUILD_STAMP=off VELT_BUILD_CACHE=off timeout 90 /home/user/w/target/debug/velt-7747 run $f 2>&1); b=$(VELT_STD=/home/user/branches/mainw/std VELT_STD_UNITS=$u VELT_BUILD_STAMP=off VELT_BUILD_CACHE=off timeout 90 /home/user/w/target-m/debug/velt run $f 2>&1)
echo "$a" | grep -q "error:" && k=refused || k=ran; [ "$a" = "$b" ] && echo "$f $u same $k" >> cmp.res || { echo "$f $u DIFFERS $k" >> cmp.res; echo "$f $u"; echo "$a" | head -3; echo "$b" | head -3; }; done; done
awk '{print $3,$4}' cmp.res | sort | uniq -c
