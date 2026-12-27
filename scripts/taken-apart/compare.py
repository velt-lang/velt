import subprocess,sys,os,glob,re,concurrent.futures as cf
S='/home/user/st'; Z=open('/home/user/zigpath').read().strip()
C={'main':('/home/user/chain/main7748/velt','/home/user/wt/main7748/std'),'join':('/home/user/tgt/dbg/debug/velt','/home/user/wt/units/std'),'instjoin':('/home/user/inst/u4/bin/veltc',None)}
use=sys.argv[2].split(','); fl=sys.argv[3].split() if len(sys.argv)>3 else []
def one(f):
    n=os.path.basename(f)[:-5]; t=open(f).read(); res=[]
    # leave out the classes main refuses
    for _ in range(14):
        w=f'{S}/w/{n}'; os.makedirs(w,exist_ok=True); open(w+'/m.velt','w').write(t); v,std=C[use[0]]
        e={k:x for k,x in os.environ.items() if not k.startswith('VELT')}; e.update(VELT_HOME=f'{S}/h{use[0]}',VELT_BUILD_CACHE=f'{S}/h{use[0]}/c',VELT_ZIG=Z); std and e.update(VELT_STD=std)
        r=subprocess.run([v,'check','m.velt'],cwd=w,env=e,capture_output=True,text=True); 
        if r.returncode==0: break
        L=t.split('\n'); bad=set()
        for ln in re.findall(r'm\.velt:(\d+):\d+: error',r.stderr):
            i=int(ln)-1
            while i>=0 and not re.match(r'(class T|function u|class W|function w|function each|function Button|function\* g)(\d+)',L[i]): i-=1
            m=re.match(r'(class T|function u|class W|function w|function each|function Button|function\* g)(\d+)',L[i]) if i>=0 else None
            if m: bad.add(m.group(2))
        if not bad: return n,'REF '+r.stderr[:300]
        for b in bad: t=re.sub(rf'(?ms)^class T{b}\b.*?^}}\n','',t); t=re.sub(rf'(?m)^function u{b}\(\).*\n','',t); t=re.sub(rf'(?m)^u{b}\(\);\n','',t)
    k=len(re.findall(r'(?m)^class T',t)); open(w+'/m.mts','w').write(t)
    node=subprocess.run(['node','--no-warnings','--experimental-transform-types','m.mts'],cwd=w,capture_output=True,text=True)
    if node.returncode: return n,'NODE '+node.stderr[-200:]
    out=[f'{k}']
    for c in use:
        v,std=C[c]; e={a:x for a,x in os.environ.items() if not a.startswith('VELT')}; e.update(VELT_HOME=f'{S}/h{c}',VELT_BUILD_CACHE=f'{S}/h{c}/c',VELT_ZIG=Z,VELT_DEBUG_ALLOC='1',VELT_PREBUILT_HOOKS='fill'); std and e.update(VELT_STD=std)
        open(w+f'/{c}.velt','w').write(t); r=subprocess.run([v,'run',*fl,f'{c}.velt'],cwd=w,env=e,capture_output=True,text=True)
        s='ok' if r.returncode==0 and r.stdout==node.stdout else f'rc{r.returncode} '+('DIFF ' if r.returncode==0 else '')+r.stderr[:200].replace('\n',' ')
        if s!='ok' and r.returncode==0:
            a,b=node.stdout.split('\n'),r.stdout.split('\n'); j=next((i for i,(x,y) in enumerate(zip(a,b)) if x!=y),-1); s+=f'line {j}: node {a[j]!r} velt {b[j]!r}'
        out.append(c+': '+s)
    return n,' | '.join(out)
os.makedirs(S+'/w',exist_ok=True)
with cf.ThreadPoolExecutor(3) as ex:
    for n,s in ex.map(one,sorted(glob.glob(f'{S}/g/{sys.argv[1]}_*.velt'))): print(n,s,flush=True)
