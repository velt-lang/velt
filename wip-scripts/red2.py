exec(open("/root/w/ab/red.py").read().split("print(len(ch)")[0])
import itertools
ok=lambda c: bad(c)
changed=True
for n in (4,3,2):
    i=0
    while i+n<=len(ch):
        t=ch[:i]+ch[i+n:]
        if ok(t): ch=t
        else: i+=1
for a,b in itertools.combinations(range(len(ch)),2):
    if b<len(ch):
        t=[c for k,c in enumerate(ch) if k not in (a,b)]
        if ok(t): ch=t
bad(ch); print("\n".join(ch))
