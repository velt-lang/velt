import re,sys
from collections import defaultdict
M=[("allocator",r"^_?mi_|velt\.heap|heapAlloc|heapFree|malloc|^free$"),
("drops, counts",r"_Gdrop|_Gdyndrop|_Gdynshare|_Gshare|strDrop|_Gretain|_Grelease|strShare"),
("proxy",r"P5proxyP|roxy"),
("records, maps",r"P6recordN|record__|P6recordP|P3mapN|P3mapP|strHash|mapKey|_ef_bf_bfSymbol_28record"),
("any glue",r"_Gany|_Gglue|any_memo|anyunbox|_Ganyindex|any__|dynamic__|P3anyP"),
("throws, error exits",r"throw|errorNew|P5errorN|unwind|_Unwind|cause"),
("strings",r"str__core|P6stringP|P6stringN|strbuf|array__join|P4textP|needle__scan|pushI64|P6numberP|memcpy|memcmp|memmove|text__|strlen"),
("arrays",r"P5arrayN|array__|P5arrayP|slice"),
("generator, async",r"\$poll|sched|_Ggen|generator|P7promise|P5async"),
("start-up data",r"P4dataN|mulberry"),
("own code",r"^_V")]
def parse(p):
    names={};c=defaultdict(int);fn=None;skip=False
    for l in open(p,errors='replace'):
        l=l.rstrip('\n')
        if not l: continue
        if l[0] in '0123456789+-*':
            q=l.split()
            if skip: skip=False; continue
            if len(q)>1: c[fn]+=int(q[1])
        elif l.startswith('fn='):
            m=re.match(r'\((\d+)\)(?: (.*))?',l[3:])
            if m.group(2): names[m.group(1)]=m.group(2)
            fn=names.get(m.group(1))
        elif l.startswith('cfn='):
            m=re.match(r'\((\d+)\)(?: (.*))?',l[4:])
            if m.group(2): names[m.group(1)]=m.group(2)
        elif l.startswith('calls='): skip=True
    return c
a,b=parse(sys.argv[1]),parse(sys.argv[2])
d=defaultdict(int);top=defaultdict(list)
for f in set(a)|set(b):
    n=re.sub(r"'\d+$",'',f or ''); v=b.get(f,0)-a.get(f,0)
    k=next((k for k,r in M if re.search(r,n)),'other'); 
    if k=='own code' and 'P3std' in n: k='other std'
    d[k]+=v; top[k].append((v,n))
t=sum(d.values()); print(f"total {t/1e6:.2f} M")
for k,v in sorted(d.items(),key=lambda x:-x[1]):
    print(f"{k:22s} {v/1e6:8.2f} {100*v/t:5.1f}%   "+'; '.join(f"{n[-48:]} {x/1e6:.1f}" for x,n in sorted(top[k],reverse=True)[:int(sys.argv[3]) if len(sys.argv)>3 else 0]))
