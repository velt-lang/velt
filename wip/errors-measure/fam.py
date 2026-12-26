# fam.py <args-file-A> <args-file-B>: functions of the page's objects, by content (bytes + relocations): duplicates, growth by family
import sys,re,subprocess,shlex,hashlib,struct,collections
def sections(p):
    d=open(p,'rb').read()
    shoff=struct.unpack_from('<Q',d,40)[0]; es,n,sx=struct.unpack_from('<HHH',d,58)
    if n==0: n=struct.unpack_from('<Q',d,shoff+32)[0]
    if sx==0xffff: sx=struct.unpack_from('<I',d,shoff+40)[0]
    S=[struct.unpack_from('<IIQQQQIIQQ',d,shoff+i*es) for i in range(n)]
    def st(o,b): e=d.index(b'\0',b+o); return d[b+o:e].decode('utf8','replace')
    names=[st(s[0],S[sx][4]) for s in S]
    rel=collections.defaultdict(list); syms=[]
    for s in S:
        if s[1]==2:
            b=S[s[6]][4]
            for k in range(s[5]//24):
                nm,info,oth,shn,val,sz=struct.unpack_from('<IBBHQQ',d,s[4]+24*k); syms.append((st(nm,b),info&15,shn,val,sz))
    for s in S:
        if s[1]==4:
            for k in range(s[5]//24): rel[s[7]].append(struct.unpack_from('<QQq',d,s[4]+24*k))
    fn={}
    for nm,t,shn,v,sz in syms:
        if t==2 and shn<n and sz: fn.setdefault(shn,(nm,sz))
    out=[]
    for i,s in enumerate(S):
        if s[1]==1 and s[2]&4 and s[5]:
            r=[]
            for o,inf,a in sorted(rel[i]):
                y=syms[inf>>32]; tgt=y[0]
                if y[1]==3 or not tgt:   # a section: its content for data, its name's kind otherwise
                    q=S[y[2]] if y[2]<n else None
                    tgt='sec:'+hashlib.md5(d[q[4]:q[4]+q[5]] if q and q[1]==1 else names[y[2]].encode() if q else b'').hexdigest()
                r.append((o,inf&0xffffffff,a,tgt))
            h=hashlib.md5(d[s[4]:s[4]+s[5]]+repr(r).encode()).digest()
            out.append((fn.get(i,(names[i],0))[0],s[5],h))
    return out
def side(f):
    a=[x for x in shlex.split(open(f).readline()) if x.endswith('.o')]; L=[]
    for x in a: L+=sections(x)
    return L
R=[]
for f in sys.argv[1:]:
    L=side(f); seen=set(); dup=0; nd=0
    for n,s,h in L:
        if h in seen: dup+=s; nd+=1
        seen.add(h)
    print(f.split('/')[-1],'functions',len(L),'bytes',sum(s for _,s,_ in L),'byte-equal copies',nd,'bytes',dup,'rest',sum(s for _,s,_ in L)-dup)
    R.append(L)
if len(R)==2:
    fam=lambda n: re.sub(r'\d+','#',re.sub(r'[Hh][0-9a-f]{8,}|\.llvm\.\d+','',n))[:70]
    c=[collections.defaultdict(lambda:[0,0]) for _ in R]
    for i,L in enumerate(R):
        for n,s,_ in L: x=c[i][fam(n)]; x[0]+=1; x[1]+=s
    k=sorted(set(c[0])|set(c[1]),key=lambda k:c[1][k][1]-c[0][k][1])
    for q in k[-22:][::-1]+k[:8]: print('%+8d  n %d -> %d  bytes %d -> %d  %s'%(c[1][q][1]-c[0][q][1],c[0][q][0],c[1][q][0],c[0][q][1],c[1][q][1],q))
