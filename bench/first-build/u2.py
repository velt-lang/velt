"""u2.py <programs>: FROM the servers (all use the package), PLAIN programs without it: types the union, flags, keys and trace facts what all servers have; object types only those all servers have"""
import sys; A0=sys.argv[1:]; sys.argv=["x"]; exec(open('/home/user/b/s1/union.py').read().split("if __name__=='__main__' and A")[0]); A=A0
def groups(other):
    "the trace facts: envs as key -> closures, tables"
    envs={}; tabs=set(); cur=None; key=None; j=[]
    i=0
    for l in other:
        k=l[0]
        if k in 'EG': cur=[l]; closed=False; envs_key=None; last=cur; G.append((cur,[])) if 0 else None; GR.append([ [l], [] ])
        elif k in 'abl': GR[-1][0].append(l)
        elif k=='n': GR[-1][1].append([l])
        elif k=='q': GR[-1][1][-1].append(l)
        elif k=='i': j=[l]
        elif k=='I': j.append(l)
        elif k=='J': tabs.add((j[1],l,j[0]))
    return tabs
def facts(P):
    global GR
    E=[];T=[]
    for p in P:
        GR=[]; T.append(groups(p[3])); E.append({tuple(k):{tuple(c) for c in cs} for k,cs in GR})
    t={x[:2] for x in T[0]}
    for x in T[1:]: t&={y[:2] for y in x}
    idx={x[:2]:x[2] for x in T[0]}
    out=[y for x in sorted(t) for y in (idx[x],x[0],x[1])]+['z00']
    for k in sorted(E[0]):
        if all(k in e for e in E):
            cs=set.intersection(*[e[k] for e in E])
            out+=list(k)+[l for c in sorted(cs) for l in c]
    return out
def starter(servers,plain):
    P=[parse(e) for e in servers]; Q=P+[parse(e) for e in plain]
    keys=[('t',i) for i in range(14)]+[('d',i) for i in range(6)]+[('c',0),('w',0),('H',0),('L',0)]+[('u',i) for i in range(2)]+[('v',i) for i in range(3)]
    skip=(('u',0),('u',1),('v',0),('v',1),('v',2),('t',5),('t',6),('d',3)); out=['0 0']; N=0; ALL=(lambda k:set.intersection(*[set(p[0].get(k,[])) for p in P]))
    two=os.environ.get('TWO')
    def ok(n,k):
        many=sum(n in p[0].get(k,[]) for p in Q)>=2
        return many if two=='1' else (many or (bool(re.search('::',n)) and std(n) and '{' not in n)) if two=='2' else n in ALL(k) or (std(n) and '{' not in n)
    for k in keys:
        if k in skip: s=set()
        elif k[0] in 'cw' or k==('t',13): s=ALL(k)
        else: s={n for p in Q for n in p[0].get(k,[]) if ok(n,k)}
        out.append(k[0]); out+=[' '+n for n in sorted(s)]; N+=len(s)*(k[0] in 'td')
    seen=set()
    for p in Q:
        for m in p[1]:
            if m[0] not in seen and (all(std(x[1:]) for x in m if x[0] in 'mpCD') if two!='1' else sum(any(m[0]==y[0] for y in q[1]) for q in Q)>=2): seen.add(m[0]); out+=m
    out[0]=f'0 {N}'; F=''.join('1' if all(p[2][i]=='1' for p in P) else '0' for i in range(26))+'00'
    return '\n'.join(out+facts(P)+['o','f'+F,'']),N
def entries(p,ds):
    E=[]
    for d in ds:
        if not d: continue
        if not os.path.isdir(f'{D}/counted-{p}-from-{d}'): fresh(); build(p,'x',src=open(f'{T}/examples/{d}.velt').read()); shutil.copytree(glob.glob(H+'/.velt/build-cache/v*/counted')[0],f'{D}/counted-{p}-from-{d}')
        f,e=entry(p,d); E.append(e)
    return f,E
SETS={'qs+t':(('warm_httq','warm_socket'),('warm_text',)),'hp+t':(('warm_http','warm_pages'),('warm_text',)),'hps+t':(('warm_http','warm_pages','warm_socket'),('warm_text',)),'hs+t':(('warm_http','warm_socket'),('warm_text',)),'h+t':(('warm_http',),('warm_text',)),'hp':(('warm_http','warm_pages'),())}
if __name__=='__main__':
    for p in A[0].split(','):
        SRC={p:open(f'{T}/examples/{p}.velt').read()}
        for v in A[1].split(','):
            f,S=entries(p,SETS[v][0]); Q=entries(p,SETS[v][1])[1] if SETS[v][1] else []
            t,N=starter(S,Q); open(f'{D}/st-{v}.txt','w').write(t); fresh(); c=glob.glob(H+'/.velt/build-cache/v*/counted')[0]; put(c,f,t.encode())
            _,o=build(p,'prof',True); size=os.path.getsize(f'{D}/out-{p}'); _,o2=build(p,'edit',True)
            cut=o[[m.start() for m in re.finditer(r'velt-lower: pass 0: [\d.]+ ms',o)][-1]:]; open(f'{D}/u2prof-{p}-{v}.txt','w').write(o)
            print(f'{p:12} {v:6} {N} names, {len(t)} B, passes {passes(o)[2:]} edit {passes(o2)} size {size} |',' // '.join(re.sub(r'cycles Closed.*','cycles..',l)[17:260] for l in cut.splitlines() if re.search('again:|grew|found:',l)),flush=True)
