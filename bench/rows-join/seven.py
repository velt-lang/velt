"""seven.py <rounds>: seven benchmarks --release, sides in turn (NAME=velt in SIDES): instructions (cachegrind, VELT_THREADS=1 VELT_RESCUE=0)
and clock of the program as it is (a sample is 10 runs) and of a longer one (outer loop raised alike on every side)."""
import os,sys,subprocess,time,glob,re,json,statistics as st,random
D='/home/user/b9'; W=D+'/sev'; NN=int(sys.argv[1]); SIDES=dict(x.split('=',1) for x in os.environ['SIDES'].split()); L=list(SIDES); Z=glob.glob(D+'/zighome/cache/zig/*/*/zig')[0]; ONLY=os.environ.get('ONLY','').split(',') if os.environ.get('ONLY') else None
B={'map_walks':('map_walks',[('r < 200; r++','r < 4000; r++')]),'weakmap_handlers':('weakmap_handlers',[('i < 400000','i < 8000000')]),'map_iter_held':('iter/map_iter_held',[('round < 60','round < 1500')]),
'map_iterators':('iter/map_iterators',[('round < 60','round < 900')]),'navigate':('json/navigate',[('round < 20','round < 100')]),'clock_now':('stdport/clock_now',[('i < 2000000','i < 10000000')]),'all_converted_first':('async/all_converted_first',[('round < 300000','round < 1500000')])}
base={k:os.environ[k] for k in ('PATH','LANG') if k in os.environ}
def build(c,n,f):
    o=f'{W}/{n}.{c}'; e=dict(base,HOME=f'{D}/H/{c.split("@")[0]}',TMPDIR=D+'/tmp',VELT_ZIG=Z)
    if c.endswith('z'): e['VELT_CLANG']=D+'/zigclang'
    if '@' in c: e['VELT_STD']=os.environ['STD_'+c.split('@')[1]]
    q=subprocess.run([SIDES[c],'build','--release',f,'-o',o],env=e,capture_output=True,text=True); assert q.returncode==0,(c,n,q.stderr[-1500:]); return o
def refs(o):
    q=subprocess.run(['valgrind','--tool=cachegrind','--cache-sim=no','--cachegrind-out-file=/dev/null',o],env=dict(base,VELT_THREADS='1',VELT_RESCUE='0'),capture_output=True,text=True); assert q.returncode==0,q.stderr[-500:]
    return int(re.search(r'I\s+refs:\s+([\d,]+)',q.stderr)[1].replace(',',''))/1e6
def clock(o,k):
    b=time.perf_counter()
    for _ in range(k): q=subprocess.run([o],env=base,stdout=subprocess.PIPE); assert q.returncode==0
    return (time.perf_counter()-b)*1000/k,q.stdout
R={}
for n,(p,subs) in B.items():
    if ONLY and n not in ONLY: continue
    s=open(f'{D}/tip/bench/{p}.velt').read(); lo=s
    for a,b in subs: assert a in lo,(n,a); lo=lo.replace(a,b)
    fs={}
    for v,t in (('',s),('-long',lo)): fs[v]=f'{W}/src/{n}{v}.velt'; open(fs[v],'w').write(t)
    ex={(c,v):build(c,n+v,fs[v]) for c in L for v in fs}
    r=R[n]={'I':{c:refs(ex[c,'']) for c in L},'t':{v:{c:[] for c in L} for v in fs}}
    for v in fs:
        k=10 if v=='' else 1; outs={c:clock(ex[c,v],k)[1] for c in L}
        assert len(set(outs.values()))==1,(n,v,outs)
        for i in range(NN):
            for c in L[i%len(L):]+L[:i%len(L)]: r['t'][v][c].append(clock(ex[c,v],k)[0])
    a=L[0]; print(f"{n}: instructions "+'  '.join(f"{c} {r['I'][c]:.1f}M ({(r['I'][c]/r['I'][a]-1)*100:+.2f}%)" for c in L))
    for v in fs:
        t=r['t'][v]; old=[c for c in L if c.startswith('0.6.0')]; N=len(t[a]); m=lambda ix:st.mean(st.median(t[c][i] for i in ix) for c in old)
        for c in L:
            rn=random.Random(1); bs=sorted((lambda ix:(st.median(t[c][i] for i in ix)/m(ix)-1)*100)([rn.randrange(N) for _ in range(N)]) for _ in range(2000))
            print(f"   {'long' if v else 'as is':6}{c:10} median {st.median(t[c]):8.2f} ms best {min(t[c]):8.2f}  {(st.median(t[c])/m(range(N))-1)*100:+6.1f}% (95 of 100: {bs[50]:+.1f} .. {bs[1949]:+.1f}); best {(min(t[c])/min(min(t[o]) for o in old)-1)*100:+.1f}%",flush=True)
json.dump(R,open(f"{D}/out-seven-{sys.argv[2]}.json",'w')); print('load',os.getloadavg()); print('SEVENEND')
