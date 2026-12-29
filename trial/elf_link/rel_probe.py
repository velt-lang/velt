from collections import Counter, defaultdict
from bisect import bisect_right
from pathlib import Path
import struct,subprocess,re,sys
def where(a):
    s=secs[bisect_right(starts,a)-1]
    return s if s[0]<=a<s[1] else (0,0,'?',0)
def data(a,n):
    start,end,section,off=where(a)
    if a+n>end: return b''
    return binary[off+a-start:off+a-start+n]
def sym(a):
    p=syms[bisect_right(symbols,a)-1]
    return p if p[0]<=a<p[1] else (0,0,'')
def group(v):
    out=defaultdict(set)
    for k,i in v.items():out[i].add(k//4096)
    return {i:len(pages) for i,pages in out.items()}
def show(v,n=12):
    pages=group(v)
    print('total',len(v),'pages',len(set(a//4096 for a in v)))
    for i,c in Counter(v.values()).most_common(n):
        print('%6d %4d'%(c,pages[i]),i)
secs=[]
for row in subprocess.check_output(['readelf','-SW','pie'],text=True).splitlines():
    m=re.match(r'\s*\[\s*\d+\]\s+(\.\S+)\s+\S+\s+([0-9a-f]+)\s+([0-9a-f]+)\s+([0-9a-f]+)',row)
    if m:
        name,adr,off,length=m.groups()
        start=int(adr,16)
        if start:secs.append((start,start+int(length,16),name,int(off,16)))
secs.sort()
starts=[s[0] for s in secs]
syms=[]
for l in open('pie.nm'):
    parts=l.split(maxsplit=3)
    if len(parts)!=4 or len(parts[1])<8:continue
    a,size=int(parts[0],16),int(parts[1],16)
    if a>=starts[0] and size:syms.append((a,a+size,parts[3].rstrip()))
syms.sort()
symbols=[p[0] for p in syms]
binary=Path('pie').read_bytes()
rels={int(p[0],16):int(p[3],16) for p in (l.split() for l in open('pie.rels')) if len(p)>=4 and p[2]=='R_X86_64_RELATIVE'}
def raw(a):
    b=data(a+8,8)
    n=int.from_bytes(b,'little')
    if n and n<64000:return data(rels[a],n)
    return b''
def path(a):
    name=raw(a)
    if name.endswith(b'.rs'):return name.decode('utf8','replace')
    return ''
def sample(a):
    x=rels[a]
    k=where(x)[2]
    rep=repr(data(x,56)) if k=='.rodata' else sym(x)[2]
    print(hex(a),k,'nm',sym(a)[2][:15],data(a+8,16).hex(),rep[:76])
if __name__=='__main__':
    show({a:(where(a)[2],where(x)[2]) for a,x in rels.items()})
    show({a:('named' if sym(a)[0] else 'unnamed',bool(path(a)),where(x)[2]) for a,x in rels.items()})
    for start in [0x402fca8,0x405d908,0x4150698]:
        content=[a for a in rels if sym(a)[0]==start]
        print(hex(start),len(content))
        for a in content[:3]: sample(a)
    anon=[a for a,x in rels.items() if where(x)[2]=='.rodata' and not path(a)]
    for a in anon[::max(1,len(anon)//14)]:sample(a)
