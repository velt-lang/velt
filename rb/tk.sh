#!/bin/bash
# tk.sh <rounds>: one and eight tasks on copies of one regex, best ms, interleaved
cd /home/user/w/rb; for r in $(seq $1); do for a in "1 test" "8 test" "1 exec" "8 exec" "1 long" "8 long"; do for t in rre reng; do echo "$t $(./R$t-tasks $a)"; done; done; done | awk '{k=$2" "$3; b1=$1" "k; if(!(b1 in b)||$5<b[b1])b[b1]=$5; ks[k]=1} END{for(k in ks)print k, b["rre "k], b["reng "k]}' | sort -k2,2 -k1,1
