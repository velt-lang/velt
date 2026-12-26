cd /tmp/c868/rev
for s in $(awk '{print substr($2,1,10)}' /tmp/c868/heads.txt); do until grep -qE "built $s|build error" /tmp/c868/r5.txt; do sleep 3; done
 echo "######## $s"; ./run.sh $s > res-$s.txt 2>&1; cut -c1-190 res-$s.txt; bash many.sh $s 2>&1 | grep 550
 VELT_RC_STATS=1 true; done
S=$(awk '/7485/{print substr($2,1,10)}' /tmp/c868/heads.txt); sed "s/^S=.*; bad=0/S=$S; bad=0/; s/for p in done held left leftheld/for p in done held left leftheld prom promheld parts/" stress.sh > stress2.sh; bash stress2.sh | sort | uniq -c | sort -rn | head -20
echo seconddone
