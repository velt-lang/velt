#!/bin/bash
# closes the DONE rows whose programs print what Node prints; the rest is listed in review.txt
: > review.txt
for f in res1 res2 res3 res4 res5 res6 res7; do [ -f $f.tsv ] && grep -P '\tDONE\t' $f.tsv | cut -f1; done | while read n; do grep -q "^$n	" closed.log && continue
 grep -qw "#$n" named.txt && { echo "$n named in a message" >> review.txt; continue; }; o=$(python3 mkdone.py $n 2>&1 | tail -1); case "$o" in "$n ok"*) ./close.sh $n cm/$n.md >/dev/null 2>>close.err && sleep 1.5;; *) echo "$o" >> review.txt;; esac; done
