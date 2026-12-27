#!/bin/bash
# cgd.sh <row> <calls>: instructions per call by function, base std against reng
for t in rwa reng; do callgrind_annotate --threshold=100 cg.$t.$1 2>/dev/null | grep -E '^ *[0-9,]+ \(' | sed -E 's/^ *([0-9,]+) \([^)]*\) +/\1 /; s/ \[.*//; s/^([0-9,]+) [^:]*:/\1 /' | tr -d , | awk -v n=$2 '{v=$1/n; $1=""; if(v>=3) printf "%.0f\t%s\n",v,$0}' > f.$t; done
awk -F'\t' 'NR==FNR{a[$2]+=$1;next}{b[$2]+=$1}END{for(k in a)if(!(k in b))b[k]=0;for(k in b){d=b[k]-a[k];if(d>4||d<-4)printf "%d\t%d\t%d\t%s\n",d,a[k],b[k],substr(k,1,150)}}' f.rwa f.reng | sort -n
