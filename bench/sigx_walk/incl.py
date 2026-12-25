import re,sys
from collections import defaultdict
def P(p):
    names={};S=defaultdict(int);C=defaultdict(int);fn=cf=None;sk=False
    for l in open(p,errors='replace'):
        l=l.rstrip('\n')
        if not l: continue
        if l[0] in '0123456789+-*':
            q=l.split()
            if len(q)<2: continue
            if sk:
                sk=False
                if cf!=fn: C[(fn,cf)]+=int(q[1])
            else: S[fn]+=int(q[1])
        elif l.startswith('fn=') or l.startswith('cfn='):
            m=re.match(r'c?fn=\((\d+)\)(?: (.*))?',l)
            if m.group(2): names[m.group(1)]=m.group(2)
            n=re.sub(r"'\d+$",'',names.get(m.group(1),''))
            if l[0]=='c': cf=n
            else: fn=n
        elif l.startswith('calls='): sk=True
    return S,C
a,b=P(sys.argv[1]),P(sys.argv[2])
S=defaultdict(int);I=defaultdict(int)
for f in b[0]: S[f]=b[0][f]-a[0].get(f,0); I[f]+=S[f]
for (f,c),v in b[1].items(): I[f]+=v-a[1].get((f,c),0)
T=sum(S.values()); print(f"{sys.argv[1]} total {T/1e6:.1f}")
for f,v in sorted(I.items(),key=lambda x:-x[1]):
    if re.search(sys.argv[3],f) and v>T*0.004: print(f"  {v/1e6:6.2f} M {100*v/T:5.1f}% incl  self {S[f]/1e6:5.2f}  {f[-95:]}")
