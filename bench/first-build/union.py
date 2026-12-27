"""union.py: starters put together from the warm-up servers' entries, each program's first build from them: passes, size, why again"""
import sys; A=sys.argv[1:]; sys.argv=['x','0','hello','hello']; exec(open('/home/user/b/s1/step1.py').read().split("if __name__")[0])
import zlib,struct
def large(d): return {os.path.relpath(f,d) for f in glob.glob(d+'/large/*/*') if os.path.isfile(f) and '.' not in os.path.basename(f)}
def recs(d):
    "key -> (shard, value) of the packed and the large entries"
    o={}
    for i in glob.glob(d+'/*.idx'):
        x=open(i,'rb').read(); pk=open(i[:-3]+'pack','rb').read() if os.path.exists(i[:-3]+'pack') else b''
        for j in range(0,len(x),56):
            k=x[j:j+32]; off,ln=struct.unpack('<QI',x[j+32:j+44])
            if ln<16384: o[k]=(i,pk[off:off+ln])
    for f in large(d): o[bytes.fromhex(f[6:].replace('/',''))]=(None,open(d+'/'+f,'rb').read()[16:])
    return o
base=recs(glob.glob(WH+'/.velt/build-cache/v*/counted')[0])
def entry(p,d):
    n={k:v for k,v in recs(f'{D}/counted-{p}-from-{d}').items() if k not in base}; assert len(n)==1,(p,d,len(n)); k,(i,v)=n.popitem(); return (k,i and os.path.basename(i)),v.decode()
def put(c,f,b):
    k,i=f; h=k.hex(); 
    if len(b)>=16384: q=f'{c}/large/{h[:2]}/{h[2:]}'; os.makedirs(os.path.dirname(q),exist_ok=True); open(q,'wb').write(struct.pack('<QQ',len(b),zlib.crc32(b))+b); return
    i=i or f'{k[0]%64:02}.idx'; q=f'{c}/{i[:-4]}'; off=os.path.getsize(q+'.pack') if os.path.exists(q+'.pack') else 0
    open(q+'.pack','ab').write(b); open(q+'.idx','ab').write(k+struct.pack('<QIQI',off,len(b),zlib.crc32(b),int(time.time()/60)))
def parse(t):
    "[(letter+index, rest)] sections: named sets by kind and place, the made types in order, the rest"
    ls=t.split('\n')[1:]; S={}; made=[]; other=[]; cur=None; n={}
    for l in ls:
        if l==' ' or not l: continue
        k=l[0]
        if k==' ': S[cur].append(l[1:])
        elif k in 'tduvcwHL' and len(l)==1: i=n.get(k,0); n[k]=i+1; cur=(k,i); S[cur]=[]
        elif k in 'rxy' and len(l)==1: cur=(k,0); S[cur]=[]
        elif k=='m': made.append([l])
        elif k in 'CDANUBTMPRSOFKp': made[-1].append(l)
        elif k=='o': pass
        elif k=='f': F=l[1:]
        else: other.append(l)
    return S,made,F,other
def std(n):
    "is every definition of this name std's or the server package's; an object type written as its members passes"
    n=re.sub(r'^[mpCD]?(adt|enum|iface|fn) ','',n)
    return all(w.startswith(('std/','http-server/')) for w in re.findall(r"[\w$./\-@]+(?=::)",n))
TR=int(os.environ.get('TR','0'))
def join(es,flags,calls,cycles,steps):
    P=[parse(e) for e in es]; out=['0 0']
    keys=[('t',i) for i in range(14)]+[('d',i) for i in range(6)]+[('c',0),('w',0),('H',0),('L',0)]+[('u',i) for i in range(2)]+[('v',i) for i in range(3)]
    N=0
    for k in keys:
        s=set()
        for S,*_ in P: s|=set(S.get(k,[]))
        if k in(('u',0),('u',1),('v',0),('v',1),('v',2),('t',5),('t',6),('d',3)): s=set()
        if k[0] in 'cw': s=set() if not calls else set.intersection(*[set(S.get(k,[])) for S,*_ in P[:1]])
        if k in(('d',4),('H',0),('L',0)) and not cycles: s=set()
        s={n for n in s if k[0] in 'cw' or std(n)}
        out.append(k[0]); out+=[' '+n for n in sorted(s)]; N+=len(s)*(k[0] in 'td')
    seen=set()
    for _,made,_,_ in P:
        for m in made:
            if m[0] not in seen and all(std(x[1:]) for x in m if x[0] in 'mpCD'): seen.add(m[0]); out+=m
    out[0]=f'0 {N}'
    if TR: out+=[l for l in P[TR-1][3] if l[0]!='h']
    F=[''.join('1' if any(p[2][i]=='1' for p in P) else '0' for i in range(28))][0]
    f=F[:24] if flags else '0'*24; f+=(F[24:26] if cycles else '00')+'0'+('1' if steps else '0'); out+=['o','f'+f,'']; return '\n'.join(out),N
VAR={'full':(1,1,1,1),'noflags':(0,1,1,1),'nocalls':(1,0,1,1),'nocycles':(1,1,0,1),'nosteps':(1,1,1,0),'types':(0,0,0,1),'types-nosteps':(0,0,0,0)}
if __name__=='__main__' and A:
    vs=A[1].split(',')
    for p in A[0].split(','):
        SRC={p:open(f'{T}/examples/{p}.velt').read()}; E=[]
        for d in os.environ.get('FROM','warm_http,warm_text,warm_socket').split(','):
            if not os.path.isdir(f'{D}/counted-{p}-from-{d}'): fresh(); build(p,'x',src=open(f'{T}/examples/{d}.velt').read()); shutil.copytree(glob.glob(H+'/.velt/build-cache/v*/counted')[0],f'{D}/counted-{p}-from-{d}')
            f,e=entry(p,d) if p!='hello' or 1 else 0; E.append(e)
        for v in vs:
            t,N=join(E,*VAR[v]); b=t.encode(); 
            fresh(); c=glob.glob(H+'/.velt/build-cache/v*/counted')[0]; put(c,f,b)
            open(f'{D}/starter-{v}.txt','w').write(t)
            _,o=build(p,'prof',True); size=os.path.getsize(f'{D}/out-{p}'); _,o2=build(p,'edit',True); open(f'{D}/uprof-{p}-{v}.txt','w').write(o)
            cut=o[[m.start() for m in re.finditer(r'velt-lower: pass 0: [\d.]+ ms',o)][-1]:]
            print(f'{p:12} {v:14} {N} names, passes {passes(o)} edit {passes(o2)} size {size} |',' // '.join(re.sub(r'cycles Closed.*','cycles..',l)[17:260] for l in cut.splitlines() if re.search('again:|grew|found:',l)),flush=True)
