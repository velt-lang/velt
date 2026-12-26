exec(open('tables.py').read().split("D=sys.argv[1]")[0]); D=sys.argv[1]
src=open('tables.py').read(); import io,contextlib
with contextlib.redirect_stdout(io.StringIO()): exec(src)
P=collections.defaultdict(set)
for k,v in G.items():
    for c in v: P[c].add(k)
short=lambda s: re.sub(r'_V3std','',re.sub(r'([PNM])\d+',r'.',s)).replace('_2f','/').replace('_3a','')[:95]
print('PER TABLE: what it alone keeps')
r=[]
for t in tables&A:
    x=F&(A-reach(G,roots,cut={t})); r.append((sum(cost(s)[1] for s in x),t,x))
for ms,t,x in sorted(r,reverse=True)[:16]:
    m=[c for c in G[t] if fn(c)]; g=[c for c in m if c.startswith('_G')]
    name=next((c for c in m if c.startswith(('_Gobjdrop','_Gdyndrop','_Gthunk','_Gobjtransfer'))),m[0] if m else '?')
    print(f'{ms:6.1f} ms {len(x):4} fns | {short(name)} | put there by {len(P[t]&A)}: {[short(p) for p in sorted(P[t]&A)][:2]}')
# transfer: every function named so, and what only they keep
def fam(pat): return {s for s in KK if re.match(pat,s)}
for name,pat in [('transfer (to another thread)',r'_G(dyn|obj|env)?_?(transfer|manycheck|manybox)'),('print (console.log, inspect, String)',r'_G(dyn|obj)?format|_Gobjtostring|_Gjstext|_V3stdP4langP5hooksP\d+inspect'),('collector trace',r'_G(obj)?trace|_Gcycle'),('any tables and conversions',r'_Gany'),('clone',r'_G(dyn|obj)?clone'),('drop',r'_G(dyn|obj)?drop|_Gqueued'),('share',r'_G(dyn)?share'),('TLS listen',r'.*tlsListen')]:
    f=fam(pat); x=F&(A-reach(G,roots,cut=f)); print(f'{name:40} own {w(f&F&A)} | with what only they reach {w(x)}')
# chain
def chain(goal):
    prev={r:None for r in roots}; q=collections.deque(roots)
    while q:
        n=q.popleft()
        if goal(n):
            o=[]
            while n: o.append(short(n)); n=prev[n]
            return ' <- '.join(o)
        for c in sorted(G.get(n,())):
            if c not in prev: prev[c]=n; q.append(c)
for g in (r'_Gdyntransfer',r'_Gobjtransfer',r'_Gobjformat',r'_Gmanycheckstrict',r'_Gtransfer'): print('CHAIN',g,':',chain(lambda n:re.match(g,n)))
c=collections.Counter()
for s in F&A:
    if s.startswith('_G'): c[kind(s)]+=cost(s)[1]
print('all glue ms',round(sum(c.values()),1),[(k,round(v,1)) for k,v in c.most_common(18)])
