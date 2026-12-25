# interleaved wall times: rounds of one process each
cd ~/velt-build/sx; R=${R:-5}; out=$1; : > $out; shift
run(){ case $1 in node:*) node ${1#node:} "${@:2}";; *) $1 "${@:2}";; esac; }
for r in $(seq $R); do for spec in "$@"; do IFS='|' read -r name prog mode <<< "$spec"
 for s in ${SC:-small-page large-table-1k deep-tree}; do case $s in small-page) a="3000 3 500";; large-table-1k) a="40 5 1";; deep-tree) a="3 3 1";; esac
 echo "$name $s $(run $prog /dev/shm/tm.html $mode $s $a)" >> $out; done; done; done
python3 - $out <<'P'
import sys,statistics as st
from collections import OrderedDict
d=OrderedDict()
for l in open(sys.argv[1]):
    n,s,*t=l.split(); d.setdefault(s,OrderedDict()).setdefault(n,[]).extend(map(float,t))
for s in d:
    for n,t in d[s].items(): print(f"{s:15s} {n:14s} median {st.median(t):9.3f} best {min(t):9.3f}  n={len(t)}")
P
