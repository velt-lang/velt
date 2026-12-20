# Summarizes time.sh output (file argument): per runner and scenario, the median of the rounds'
# medians and the best min, in ms.
awk '{ r=$1; sub(/^[^ ]+ /,""); match($0,/"scenario":"[^"]+"/); s=substr($0,RSTART+12,RLENGTH-13);
       match($0,/"median_ms":[0-9.]+/); m=substr($0,RSTART+12,RLENGTH-12);
       match($0,/"min_ms":[0-9.]+/); n=substr($0,RSTART+9,RLENGTH-9);
       k=r" "s; med[k]=med[k]" "m; if (!(k in mn) || n+0<mn[k]+0) mn[k]=n }
     END { for (k in med) { c=split(med[k],a," "); for(i=1;i<=c;i++)for(j=i+1;j<=c;j++)if(a[j]+0<a[i]+0){t=a[i];a[i]=a[j];a[j]=t}
           printf "%s median=%s min=%s rounds=%d\n", k, a[int((c+1)/2)], mn[k], c } }' "$1" | sort
