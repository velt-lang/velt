import io,contextlib
src=open('families.py').read().split("print('PER TABLE")[0]
exec(src)
g2=lambda s: '/'.join(re.findall(r'P\d+([a-z_0-9]+?)(?=[PNM]\d)',s)[:3]) if s.startswith('_V3std') else kind(s) if s.startswith('_G') else re.match(r'_V\d+([a-z_0-9]+)',s)[1][:12] if s.startswith('_V') else s[:14]
def cut(names,label):
    x=F&(A-reach(G,roots,cut=set(names))); c=collections.Counter(); 
    for s in x: c[g2(s)]+=cost(s)[1]
    print(label,w(x),[(k,round(v,1)) for k,v in c.most_common(9)])
def find(p): return [n for n in A if re.search(p,n)]
def chain(goal,cut=()):
    prev={r:None for r in roots}; q=collections.deque(roots)
    while q:
        n=q.popleft()
        if goal(n):
            o=[]
            while n: o.append(short(n)); n=prev[n]
            return ' <- '.join(o)
        for c in sorted(G.get(n,())):
            if c not in prev and c not in cut: prev[c]=n; q.append(c)
print('all',w(F&A))
oc=find(r'response__bodyN\d+otherChunks'); rc=find(r'response__bodyN\d+responseChunks'); print(oc[:6],rc[:4])
cut(oc,'without otherChunks'); cut(oc+rc,'without responseChunks')
print('CHAIN',chain(lambda n:n in oc)); print('CHAIN2',chain(lambda n:n in rc))
for n in oc+rc: print(short(n),'called by',[short(p) for p in sorted(P[n]&A)][:8])
for lab,p in [('compress',r'^(\d+\.o:)?_V3stdP8compress'),('fetch client',r'^(\d+\.o:)?_V3stdP3netP4httpP5fetchP(6client|\d+client)'),('all of fetch',r'^(\d+\.o:)?_V3stdP3netP4httpP5fetch'),('websocket',r'^(\d+\.o:)?_V3stdP3netP9websocket'),('tls',r'^(\d+\.o:)?_V3stdP3netP3tls'),('crypto',r'^(\d+\.o:)?_V3stdP6crypto'),('h2',r'^(\d+\.o:)?_V13http_2dserverP2h2'),('formdata',r'.*[fF]orm_?_?[dD]ata'),('sort',r'^(\d+\.o:)?_V3stdP4langP4sort'),('url',r'^(\d+\.o:)?_V3stdP3netP3url')]:
    c=find(p); cut(c,f'{lab}: {len(c)} symbols, without'); 
    if c: print('    first:',chain(lambda n:n in set(c))[:420])
