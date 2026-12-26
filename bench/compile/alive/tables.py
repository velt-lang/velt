import pickle,sys,collections,re
D=sys.argv[1]; (S,K,E),(S2,K2,E2)=pickle.load(open(D+'/graph.pkl','rb'))
C={}
for l in open('chat-references.txt'):
    f=l.rstrip('\n').split('\t')
    if f[0]=='FUNC': C[f[1]]=(int(f[3]),float(f[4]))
# unknown cost: by size, the ratio of the known
kn=[s for s in K if K[s]=='FUNC' and s in C]; ra=sum(C[s][1] for s in kn)/sum(S[s] for s in kn); rs=sum(C[s][0] for s in kn)/sum(S[s] for s in kn)
def cost(s): return C.get(s) or (S[s]*rs,S[s]*ra)
def w(X): X=[s for s in X if K.get(s)=='FUNC']; return f"{len(X):5} fns {sum(cost(s)[0] for s in X):7.0f} stmts {sum(cost(s)[1] for s in X):6.1f} ms {sum(S[s] for s in X)//1000:5} KB"
KK=dict(K2);KK.update(K); G=collections.defaultdict(set)
for A in (E,E2):
    for k,v in A.items(): G[k]|=v
def reach(G,r,skip=lambda n:False,cut=()):
    seen=set(r);t=list(r)
    while t:
        for c in G.get(t.pop(),()):
            if c not in seen and not skip(c) and c not in cut: seen.add(c);t.append(c)
    return seen
roots=[r for r in ('velt_main','main') if r in K]+[k for k in K2 if k.startswith('main')]
F={k for k in K if K[k]=='FUNC'}
A=reach(G,roots)
# a table: data that names two functions or more, or one of glue; not one closure's code
fn=lambda n:KK.get(n)=='FUNC'
tables={n for n in KK if KK[n]!='FUNC' and sum(fn(c) for c in G.get(n,()))>=2}
R=reach(G,roots,skip=lambda n:n in tables)
only=F&(A-R)
print('all reached',w(F&A)); print('only through a table',w(only), 'tables reached',len(tables&A))
def kind(s):
    m=re.match(r'_G([a-z]+)',s); return 'glue '+m[1] if m else ('std' if s.startswith('_V3std') else 'http-server' if 'http' in s[:16] else 'other')
g=collections.defaultdict(list)
for s in only: g[kind(s)].append(s)
for k,v in sorted(g.items(),key=lambda x:-sum(cost(s)[1] for s in x[1]))[:34]: print(f'   {k:22}',w(v))
def tk(t):
    ks={re.match(r'_G([a-z]+)',c)[1] for c in G[t] if re.match(r'_G([a-z]+)',c)}
    if any(k.startswith('any') for k in ks): return 'any table'
    if len(G[t])>40: return 'large list ('+str(len(G[t]))+')'
    if ks&{'dyndrop','drop','objdrop','transfer','format','objtransfer','clone','share'}: return 'class/interface table'
    return 'other'
c=collections.Counter(tk(t) for t in tables&A); print(c)
# what each kind of table alone keeps: cut that kind
for k in c:
    cut={t for t in tables if tk(t)==k}
    print(f'   without {k:24} goes',w(F&(A-reach(G,roots,cut=cut))))
# without one kind of slot
kinds=collections.Counter(re.match(r'_G([a-z]+)',c)[1] for t in tables&A for c in G[t] if re.match(r'_G([a-z]+)',c))
print('slots by kind',kinds.most_common(40))
for k,_ in kinds.most_common(26):
    H={n:({c for c in v if not c.startswith('_G'+k+'_')} if n in tables else v) for n,v in G.items()}
    x=F&(A-reach(H,roots)); 
    print(f'   slot {k:14} alone keeps',w(x))
pickle.dump((G,KK,S,A,only,tables,roots),open(D+'/b.pkl','wb'))
