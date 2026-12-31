#!/usr/bin/env bash
# A, B, by hand and sigx on Node in turn: ms a render, medians of the rounds' medians. usage: ab_time.sh [rounds] [shapes…]
cd "$(dirname "$0")/../out"; export NODE_ENV=production
rounds=${1:-15}; shift || true
declare -A n=([list]=1500 [small-page]=8000 [large-table-1k]=200 [deep-tree]=5)
for r in $(seq $rounds); do for s in ${@:-list small-page large-table-1k deep-tree}; do
  echo "hand $(./bench hand $s time ${n[$s]})"; echo "A $(./bench ui $s time ${n[$s]})"; echo "B $(./bench-b ui $s time ${n[$s]})"
  if [ $s = list ]; then echo "sigx $(node node/list.mjs time 700)"; else echo "sigx $(node node/shapes.mjs $s time $((${n[$s]} / 2 + 1)))"; fi
done; done | awk '{k=$3" "$1; c[k]++; v[k,c[k]]=$5+0; if(!(k in b)||$7+0<b[k]) b[k]=$7+0} END{for(k in c){m=c[k]; for(i=1;i<=m;i++)a[i]=v[k,i]; for(i=1;i<=m;i++)for(j=i+1;j<=m;j++)if(a[j]<a[i]){t=a[i];a[i]=a[j];a[j]=t} printf "%-24s median %.4f  best %.4f  spread %.4f-%.4f\n",k,a[int((m+1)/2)],b[k],a[1],a[m]}}' | sort
