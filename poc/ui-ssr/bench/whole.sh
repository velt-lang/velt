#!/usr/bin/env bash
# The server's half of the whole table A | B, in turn. usage: whole.sh time|threads|http [rounds]
cd "$(dirname "$0")/../out"; what=$1; rounds=${2:-7}
median='{k=$1; for(i=2;i<NF;i++)k=k" "$i; c[k]++; v[k,c[k]]=$NF+0} END{for(k in c){m=c[k]; for(i=1;i<=m;i++)a[i]=v[k,i]; for(i=1;i<=m;i++)for(j=i+1;j<=m;j++)if(a[j]<a[i]){t=a[i];a[i]=a[j];a[j]=t} printf "%-34s median %s  (%s to %s)\n",k,a[int((m+1)/2)],a[1],a[m]}}'
case $what in
time) # ms a render
  for r in $(seq $rounds); do while read -r s n; do
    echo "$s A $(./bench ui $s time $n | awk '{print $4+0}')"; echo "$s B $(./bench-b ui $s time $n | awk '{print $4+0}')"
    [ $s = deep-tree ] && echo "$s B-plain $(./bench-b plain $s time $n | awk '{print $4+0}')"
  done <<< $'list 1500\nsmall-page 20000\nlarge-table-1k 300\ndeep-tree 8'; done | awk "$median" | sort ;;
threads) # renders a second
  export VELT_THREADS=4
  for r in $(seq $rounds); do while read -r s n; do for t in 1 4; do
    echo "$s $t A $(./bench ui $s threads $t $n | awk '{print $5}')"; echo "$s $t B $(./bench-b ui $s threads $t $n | awk '{print $5}')"
  done; done <<< $'list 4000\nsmall-page 150000\nlarge-table-1k 800\ndeep-tree 5'; done | awk "$median" | sort ;;
http)
  oha=${OHA:-/root/tools/bin/oha}; export PORT=3333
  for r in $(seq $rounds); do for path in /list /table; do for t in 1 4; do for m in A B; do
    c=0; load=1-3; [ $t = 4 ] && c=0-3 && load=0-3; prog=./server; [ $m = B ] && prog=./server-b
    VELT_THREADS=$t taskset -c $c $prog > server.log 2>&1 & pid=$!; sleep 0.4
    taskset -c $load $oha -z 1s -c 64 --no-tui "http://127.0.0.1:$PORT$path" > /dev/null 2>&1
    taskset -c $load $oha -z 2s -c 64 --no-tui "http://127.0.0.1:$PORT$path" 2>&1 | awk -v k="$path $t $m" '/Requests\/sec/{print k,"requests/s",$2} /99.00%/{print k,"p99-"$4,$3}'
    echo "$path $t $m MB $(awk '/VmRSS/{print $2/1024}' /proc/$pid/status)"
    kill $pid; wait $pid 2>/dev/null
  done; done; done; done | awk "$median" | sort ;;
esac
