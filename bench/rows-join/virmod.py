import re,collections
def load(p):
    F={};cur=None
    for l in open(p):
        m=re.match(r'fn#\d+ \S+ (\S+?)\(',l) or re.match(r'fn#\d+ (?:\S+ )*?(_\S+?)\(',l)
        if m and l.startswith('fn#'): cur=m[1]; F[cur]=0
        elif cur: F[cur]+=1
    return F
def mod(s):
    m=re.match(r'_[VR]((?:\d+[^P]*?|(?:P\d+\w*?)))',s)
    p=re.findall(r'P(\d+)',s); out=[];i=2
    if s.startswith('_G'): return 'glue '+re.match(r'_G([a-z]+)',s)[1]
    while i<len(s):
        m=re.match(r'P?(\d+)',s[i:]); 
        if not m or (out and s[i]!='P'): break
        n=int(m[1]); i+=len(m[0]); out.append(s[i:i+n]); i+=n
    return '/'.join(out[:3])
A=load('tmp/vir-0.6.0.txt');B=load('tmp/vir-join+p.txt'); print(len(A),sum(A.values()),len(B),sum(B.values()))
a=collections.Counter();b=collections.Counter();fa=collections.Counter();fb=collections.Counter()
for k,v in A.items(): a[mod(k)]+=v; fa[mod(k)]+=1
for k,v in B.items(): b[mod(k)]+=v; fb[mod(k)]+=1
for k in sorted(set(a)|set(b),key=lambda k:-(b[k]-a[k]))[:22]: print(f'{k:40} lines {a[k]:7} -> {b[k]:7}  functions {fa[k]:4} -> {fb[k]:4}')
print('largest in the join:',sorted(((v,k[:90],A.get(k)) for k,v in B.items()),reverse=True)[:12])
