import pickle,sys,collections,re
D=sys.argv[1]; (S,K,E),(S2,K2,E2)=pickle.load(open(D+'/graph.pkl','rb'))
C={}
for l in open('chat-references.txt'):
    f=l.rstrip('\n').split('\t')
    if f[0]=='FUNC': C[f[1]]=(int(f[3]),float(f[4]))
def cost(s): return C.get(s,(0,0.0))
def w(X): X=[s for s in X if K.get(s)=='FUNC']; return f"{len(X)} fns, {sum(cost(s)[0] for s in X)} stmts, {sum(cost(s)[1] for s in X):.1f} ms, {sum(S[s] for s in X)//1000} KB"
F={k for k in K if K[k]=='FUNC'}
print('cost known for',sum(s in C for s in F),'of',len(F))
G=collections.defaultdict(set)
for A in (E,E2):
    for k,v in A.items(): G[k]|=v
def reach(G,r):
    seen=set(r);t=list(r)
    while t:
        for c in G.get(t.pop(),()):
            if c not in seen: seen.add(c);t.append(c)
    return seen
roots=[r for r in ('velt_main','main') if r in K]
R=reach(E,roots); R2=reach(G,roots+['entry:'+k for k in K2 if False]+[k for k in K2 if k.startswith('main')])
print('reached inside x.o alone:',w(R)); print('not reached:',w(F-R)); print('reached with std objects:',w(R2)); D0=F-R2; print('still not:',w(D0))
via=F&(R2-R); 
def grp(s):
    if s.startswith('_G'): return 'glue '+re.match(r'_G([a-z]+)',s)[1] if re.match(r'_G([a-z]+)',s) else 'glue'
    m=re.match(r'_V3std((?:P\d+[a-z_0-9]+?(?=P\d|N\d|M\d))+)',s)
    if m:
        p=re.findall(r'P\d+([a-z_]+)',s); return 'std/'+'/'.join(p[:2])
    return re.match(r'_V\d+([a-z_\-]+)',s)[1] if re.match(r'_V\d+([a-z_\-]+)',s) else s[:12]
print('via std objects by group',collections.Counter(grp(s) for s in via).most_common(14))
print('dead by group',collections.Counter(grp(s) for s in D0).most_common(30))
P=collections.defaultdict(set)
for k,v in G.items():
    for c in v: P[c].add(k)
top=[s for s in D0 if not (P[s]-{s})]
print('dead with no reference at all',w(top),collections.Counter(grp(s) for s in top).most_common(12))
for s in sorted(top,key=lambda s:-cost(s)[1])[:25]: print('  ',round(cost(s)[1],2),S[s],s[:150])
pickle.dump((D0,R2),open(D+'/dead.pkl','wb'))
