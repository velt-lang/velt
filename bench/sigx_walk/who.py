import re,sys
from collections import Counter
A=('mi_malloc','_mi_theap_malloc_zero','velt.heap.alloc','velt.heap.realloc','mi_realloc','mi_zalloc','velt_heap_alloc')
def cnt(p):
    names={};c=Counter();fn=cf=None;free=0
    for l in open(p,errors='replace'):
        if l.startswith('cfn=') or l.startswith('fn='):
            m=re.match(r'c?fn=\((\d+)\)(?: (.*))?',l.rstrip())
            if m.group(2): names[m.group(1)]=m.group(2)
            n=re.sub(r"'\d+$",'',names.get(m.group(1),''))
            if l[0]=='c': cf=n
            else: fn=n
        elif l.startswith('calls=') and cf:
            k=int(l[6:].split()[0])
            if cf=='mi_free': free+=k
            if cf in A and fn not in A and not fn.startswith('_?mi_'): c[fn]+=k
    return c,free
a,fa=cnt(sys.argv[1]);b,fb=cnt(sys.argv[2]); d={k:b[k]-a[k] for k in b}
print(sys.argv[1],'allocs',sum(d.values()),'frees',fb-fa)
for k,v in sorted(d.items(),key=lambda x:-x[1])[:int(sys.argv[3])]: print(f"  {v/1000:7.1f} a row  {k[-105:]}")
