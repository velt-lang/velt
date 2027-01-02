#!/bin/bash
# show.sh <n>...: programs and the three outputs, cut
for n in "$@"; do for p in /home/user/iss/progs/$n/*.velt /home/user/iss/progs/$n/*.veltx; do [ -f "$p" ] || continue
m=$p.out/main v=$p.out/v060 k=$p.out/node
echo "### $n/$(basename $p)"
for f in main v060 node; do [ -f $p.out/$f ] || continue
 if [ $f = v060 ] && cmp -s $m $v; then echo "[v060 = main]"; continue; fi
 if [ $f = node ] && cmp -s $m $k; then echo "[node = main]"; continue; fi
 echo "[$f] $(grep -vE '^ *at |^ *\^+ *$|^Node.js|^$' $p.out/$f | head -${L:-12} | cut -c1-${C:-170})"; tail -1 $p.out/$f | grep '^exit' ; done; done; done
