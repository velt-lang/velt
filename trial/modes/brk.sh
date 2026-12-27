cd /home/user/wci; export VELT_BUILD_CACHE=off
find tests/golden -name '*.velt' | sort | awk 'NR%60==7' > /home/user/rows/nt/sample.txt
wc -l < /home/user/rows/nt/sample.txt
for b in none demote kept edges matches loops cursor rebind callback held generic getter; do
 rm -f /home/user/rows/nt/brk/$b.*; mkdir -p /home/user/rows/nt/brk
 xargs -P 3 -I{} -a /home/user/rows/nt/sample.txt bash -c 'VELT_NOTES_BREAK='$b' VELT_NOTES=/home/user/rows/nt/brk/'$b'.$(echo {} | tr / _) timeout 100 target/debug/velt-nt2 check {} >/dev/null 2>&1'
 cat /home/user/rows/nt/brk/$b.* > /home/user/rows/nt/brk/$b; rm -f /home/user/rows/nt/brk/$b.*
 echo "$b: $(awk '$1=="today"{t+=$2;s+=$4}END{print t, t-s, "functions differ"}' /home/user/rows/nt/brk/$b) $(grep -c 'DIFF-today late' /home/user/rows/nt/brk/$b) late $(grep 'DIFF-today [ksf]' /home/user/rows/nt/brk/$b | awk '{print $2}' | sort | uniq -c | tr '\n' ' ')"
done
