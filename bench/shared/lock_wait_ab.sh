#!/bin/bash
# Fairness and throughput, base against the head (wall clock, interleaved, medians of 15).
set -u
B=~/velt-build/argv-s89; W=$B/rows; R=$B/mx
V="base head"
for r in $V; do
  t=$W/head2; s=$B/mx-head
  if [ $r = base ]; then t=$W/base; s=$B/mx-base; else
    mkdir -p $s; [ -d $s/std ] || cp -r $B/mx-head/std $s/std

  fi
  for p in fair2 lms; do VELT_STD=$s/std VELT_BUILD_CACHE=$R/cacheL-$r $t/release/velt build --release $R/$p.velt -o $R/$p.L$r 2>&1 | grep -E '^error'; done
done
uptime
for h in 500 5000; do for k in 4 8; do for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do for r in $V; do
  echo "fair $r h=$h/k=$k $(VELT_THREADS=12 timeout 60 $R/fair2.L$r $k $h)"
done; done; done; done > $R/fairF.txt
for k in 1 2 4 8 16; do for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do for r in $V; do
  echo "tp $r k=$k $(VELT_THREADS=8 timeout 60 $R/lms.L$r mutex $k 50)"
done; done; done > $R/tpF.txt
uptime
awk 'function med(s,  n,a,i,j,t){n=split(s,a," ");for(i=1;i<=n;i++)for(j=i+1;j<=n;j++)if(a[j]+0<a[i]+0){t=a[i];a[i]=a[j];a[j]=t}return a[int((n+1)/2)]}
/^fair/{k=$3" "$2; T[k]=T[k]" "$4; M[k]=M[k]" "$6; H[k]=H[k]" "($7/$4); next} /^tp/{P[$3" "$2]=P[$3" "$2]" "$NF}
END{for(k in T)print "fair",k,"median total ms",med(T[k]),"median longest ms",med(M[k]); for(k in P)print "tp",k,"median Mop/s",med(P[k])}' $R/fairF.txt $R/tpF.txt | sort
echo MX10_DONE
