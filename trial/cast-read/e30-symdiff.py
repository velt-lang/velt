from pathlib import Path
from collections import Counter
import re,sys
def symbols(name):
    entries={}
    for line in Path(name+'.sym').read_text().splitlines():
        p=line.split()
        if len(p)!=4 or p[2].lower()!='t':continue
        address,n,_,symbol=p
        if not int(n,16):continue
        k=(address,n)
        if k not in entries:entries[k]=symbol
    out=Counter()
    for (a,n),name in entries.items():
        out[name]+=int(n,16)
    return out
for p in sys.argv[1:]:
    a,b=(symbols(p+'-'+s) for s in ('pre','post'))
    print(p, 'distinct named code',sum(a.values()),sum(b.values()),'net',sum(b.values())-sum(a.values()),'combined + and -',sum((b-a).values()),sum((a-b).values()))
    for x in sorted(a.keys()|b.keys(),key=lambda x:-abs(a[x]-b[x]))[:32]:
        print(f'{b[x]-a[x]:+6} {a[x]:5} {b[x]:5} {x[:118]}')
