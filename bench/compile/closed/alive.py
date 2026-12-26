import subprocess,re,collections,bisect,sys,pickle
OBJ=sys.argv[1]; LIM=float(sys.argv[2]) if len(sys.argv)>2 else 2.0
exec(open('/home/user/build/ab/closed.py').read().split("\nif __name__")[0])
import urllib
T={}
try: T={s:(st,ms*0.77) for s,st,ms in rows(open('/home/user/build/kf/ch/e0.3',errors='replace').read())}
except Exception as e: print(e)
sec={}
for l in subprocess.run(['readelf','-SW',OBJ],capture_output=True,text=True).stdout.splitlines():
    m=re.match(r'\s*\[\s*(\d+)\]\s+(\S+)',l)
    if m: sec[m[1]]=m[2]
byname={v:k for k,v in sec.items()}
size={}; kind={}; at=collections.defaultdict(list); byid={}
for l in subprocess.run(['readelf','-sW',OBJ],capture_output=True,text=True).stdout.splitlines():
    f=l.split()
    if len(f)<8 or not f[0][:-1].isdigit(): continue
    n=f[7]; 
    if f[3] in('FUNC','OBJECT') and f[6]!='UND':
        key=n if n not in size else n+'#'+f[0][:-1]
        size[key]=int(f[2],0); kind[key]=f[3]; at[f[6]].append((int(f[1],16),key))
for v in at.values(): v.sort()
starts={k:[a for a,_ in v] for k,v in at.items()}
def owner(s,off):
    v=starts.get(s); 
    if not v: return None
    i=bisect.bisect_right(v,off)-1; return at[s][i][1] if i>=0 else None
E=collections.defaultdict(set); cur=None
for l in subprocess.run(['readelf','-rW',OBJ],capture_output=True,text=True).stdout.splitlines():
    m=re.match(r"Relocation section '\.rela?(\S+)'",l)
    if m: cur=byname.get(m[1]) if not any(x in m[1] for x in('debug','eh_frame')) else None; continue
    f=l.split()
    if cur is None or len(f)<5 or not re.match(r'^[0-9a-f]{16}$',f[0]): continue
    t=f[4]; o=owner(cur,int(f[0],16))
    if o is None: continue
    if t in byname:
        add=int(''.join(f[5:7]).replace('+','').replace('-','-') or '0',16) if len(f)>5 else 0
        t=owner(byname[t],add)
    if t in size: E[o].add(t)
F=[k for k in kind if kind[k]=='FUNC']
def grp(s):
    p=path(s)
    if s.startswith('_G'): return 'glue'
    if p and p.startswith('std'): 
        g=group(p); return g
    if p and p.startswith('http'): return 'http-server'
    if 'sqlite' in s: return 'sqlite'
    return 'program and rest'
print('functions',len(F),'bytes of code',sum(size[f] for f in F),'; known ms for',sum(f in T for f in F))
root=[k for k in F if k in('velt_main','main')]; 
glob=[k for k in F if k in('velt_main','main')]
def reach(r,cut=()):
    seen=set(r); todo=list(r)
    while todo:
        for c in E[todo.pop()]:
            if c not in seen and c not in cut: seen.add(c); todo.append(c)
    return seen
def w(S): S=[s for s in S if kind[s]=='FUNC']; return len(S),sum(T.get(s,(0,0))[0] for s in S),round(sum(T.get(s,(0,0))[1] for s in S),1),round(sum(size[s] for s in S)/1e3)
R=reach(root); print('roots',root,'reached (functions, statements, ms, KB)',w(R),'| not reached',w(set(F)-R))
u=collections.Counter(grp(s) for s in set(F)-R); print('not reached by group',u.most_common(12))
g=collections.defaultdict(list)
for s in F: g[grp(s)].append(s)
for k,v in sorted(g.items(),key=lambda x:-w(x[1])[2]): print(f'  {k:26}',w(v))
# dominators over the reached graph
import itertools
order=[]; vis={root[0]}; st=[(root[0],iter(sorted(E[root[0]])))]
while st:
    n,it=st[-1]
    for c in it:
        if c not in vis: vis.add(c); st.append((c,iter(sorted(E[c])))); break
    else: order.append(n); st.pop()
num={n:i for i,n in enumerate(order)}; pred=collections.defaultdict(list)
for s in vis:
    for c in E[s]: pred[c].append(s)
idom={root[0]:root[0]}; ch=True
while ch:
    ch=False
    for n in reversed(order[:-1]):
        new=None
        for p in pred[n]:
            if p in idom:
                if new is None: new=p
                else:
                    a,b=p,new
                    while a!=b:
                        while num[a]<num[b]: a=idom[a]
                        while num[b]<num[a]: b=idom[b]
                    new=a
        if idom.get(n)!=new: idom[n]=new; ch=True
sz=collections.defaultdict(lambda:[0,0,0.0,0,collections.Counter()])
for n in order:
    z=sz[n]
    if kind[n]=='FUNC': z[0]+=1; z[1]+=T.get(n,(0,0))[0]; z[2]+=T.get(n,(0,0))[1]; z[3]+=size[n]; z[4][grp(n)]+=1
    if n!=root[0]:
        p=sz[idom[n]]
        for i in range(4): p[i]+=z[i]
        p[4].update(z[4])
show=lambda s: re.sub(r'_T\d+_?.*','<..>',s)[:100]
print('what ONE symbol alone keeps alive (functions, statements, ms, KB)')
for n,z in sorted(sz.items(),key=lambda x:-x[1][2]):
    if z[2]>=LIM: print(f'{z[0]:5}{z[1]:7}{z[2]:7.1f}{z[3]//1000:6}K {show(n)} <- {show(idom[n])} ({len(pred[n])}) {dict(z[4].most_common(3))}')
pickle.dump((dict(E),size,kind,T),open('/home/user/build/ab/graph.pkl','wb'))
